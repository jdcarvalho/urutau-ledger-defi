import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { api } from "../api";
import type { UrutauSyncLink } from "../bindings/UrutauSyncLink";
import type { UrutauSyncPhones } from "../bindings/UrutauSyncPhones";
import { Modal } from "../components/Modal";
import { QrCode } from "../components/QrCode";
import { errorText } from "../errors";
import { confirmAction } from "../files";
import { useFmt } from "../store";

const POLL_MS = 3000;
const NAMES: Record<string, string> = {
  iphone: "iPhone",
  ipad: "iPad",
  android: "Android",
  mac: "Mac",
  windows: "Windows",
  linux: "Linux",
};

/**
 * Phones and browsers that only read the account, in the web app. Linking is offered once the
 * service says the web app is open; until then, or offline, nothing is shown.
 */
export function LinkedPhones() {
  const { t } = useTranslation();
  const f = useFmt();
  const [data, setData] = useState<UrutauSyncPhones | null>(null);
  const [linking, setLinking] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(() => api.urutauSyncPhones().then(setData, () => undefined), []);
  useEffect(() => void load(), [load]);
  const close = useCallback(() => {
    setLinking(false);
    void load();
  }, [load]);

  if (!data || (!data.available && data.phones.length === 0)) return null;
  const name = (platform: string | null) => NAMES[platform ?? ""] ?? t("sync.phones.unknown");
  const unlink = async (id: string, label: string) => {
    if (!(await confirmAction(t("sync.phones.unlinkConfirm", { name: label })))) return;
    setError(null);
    try {
      await api.urutauSyncUnlinkPhone(id);
    } catch (e) {
      setError(errorText(e));
    }
    await load();
  };

  return (
    <div className="sync-phones">
      <h4>{t("sync.phones.title")}</h4>
      <p className="muted small">{t("sync.phones.intro")}</p>
      {data.phones.length > 0 && (
        <ul>
          {data.phones.map((p) => (
            <li key={p.id}>
              <span>
                <strong>{name(p.platform)}</strong>{" "}
                <span className="muted small">
                  {t("sync.phones.linkedAt", { when: f.date(p.linkedAt) })}
                  {p.lastSeenAt && ` · ${t("sync.phones.seenAt", { when: f.date(p.lastSeenAt) })}`}
                </span>
              </span>
              <button className="btn" onClick={() => void unlink(p.id, name(p.platform))}>
                {t("sync.phones.unlink")}
              </button>
            </li>
          ))}
        </ul>
      )}
      {error && (
        <p className="error-text" role="alert">
          {error}
        </p>
      )}
      {data.available && (
        <div className="row-actions">
          <button className="btn primary" onClick={() => setLinking(true)}>
            {t("sync.phones.link")}
          </button>
        </div>
      )}
      {linking && <LinkDialog onClose={close} />}
    </div>
  );
}

function LinkDialog({ onClose }: { onClose: () => void }) {
  const { t } = useTranslation();
  const [link, setLink] = useState<UrutauSyncLink | null>(null);
  const [left, setLeft] = useState(0);
  const [done, setDone] = useState(false);
  const [copied, setCopied] = useState(false);
  const [error, setError] = useState<string | null>(null);
  /** The code on screen, to cancel it when the dialog closes before it is used. */
  const open = useRef<string | null>(null);
  const started = useRef(false);

  const make = useCallback(async () => {
    setError(null);
    setCopied(false);
    try {
      const made = await api.urutauSyncLinkPhone();
      open.current = made.id;
      setLink(made);
      setLeft(made.expiresIn);
    } catch (e) {
      setError(errorText(e));
    }
  }, []);

  useEffect(() => {
    // Once, also in development, where effects run twice: each call cancels the code before.
    if (started.current) return;
    started.current = true;
    void make();
  }, [make]);

  useEffect(() => {
    if (!link || done) return;
    const end = Date.now() + link.expiresIn * 1000;
    const tick = setInterval(() => setLeft(Math.max(0, Math.round((end - Date.now()) / 1000))), 1000);
    const poll = setInterval(() => {
      if (Date.now() > end + POLL_MS) return;
      void api.urutauSyncPhones().then(
        (d) => {
          if (!d.phones.some((p) => p.id === link.id)) return;
          open.current = null;
          setDone(true);
        },
        () => undefined,
      );
    }, POLL_MS);
    return () => {
      clearInterval(tick);
      clearInterval(poll);
    };
  }, [link, done]);

  const close = useCallback(() => {
    // Used in the last seconds, it would be in the list: only a code still unused is cancelled.
    const id = open.current;
    open.current = null;
    const cancel = async () => {
      if (!id) return;
      const { phones } = await api.urutauSyncPhones();
      if (!phones.some((p) => p.id === id)) await api.urutauSyncUnlinkPhone(id);
    };
    void cancel().catch(() => undefined);
    onClose();
  }, [onClose]);

  return (
    <Modal
      title={t("sync.phones.link")}
      onClose={close}
      footer={
        <button className={`btn ${done ? "primary" : ""}`} onClick={close}>
          {done ? t("sync.phones.finish") : t("common.cancel")}
        </button>
      }
    >
      {done ? (
        <p role="status">
          <span className="ok-text">✓</span> {t("sync.phones.done")}
        </p>
      ) : (
        <div className="sync-link">
          <ol>
            <li>{t("sync.phones.step1")}</li>
            <li>{t("sync.phones.step2")}</li>
            <li>{t("sync.phones.step3")}</li>
          </ol>
          {link && left > 0 && (
            <>
              <QrCode text={link.url} size={208} label={t("sync.phones.qrLabel")} />
              <p className="muted small">
                {t("sync.phones.expires", {
                  time: `${Math.floor(left / 60)}:${String(left % 60).padStart(2, "0")}`,
                })}
              </p>
              <p className="muted small">{t("sync.phones.noCamera")}</p>
              <div className="sync-key-row">
                <code className="sync-key">{link.code}</code>
                <button
                  className="btn"
                  onClick={() =>
                    void navigator.clipboard?.writeText(link.code).then(
                      () => setCopied(true),
                      () => undefined,
                    )
                  }
                >
                  {copied ? `✓ ${t("sync.copiedKey")}` : t("sync.copyKey")}
                </button>
              </div>
            </>
          )}
          {((link && left === 0) || error) && (
            <>
              <p className={error ? "error-text" : ""} role="alert">
                {error ?? t("sync.phones.expired")}
              </p>
              <button className="btn primary" onClick={() => void make()}>
                {t("sync.phones.again")}
              </button>
            </>
          )}
          <p className="muted small">{t("sync.phones.warning")}</p>
        </div>
      )}
    </Modal>
  );
}
