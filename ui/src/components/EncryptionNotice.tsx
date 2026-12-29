import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { api } from "../api";
import { useApp } from "../store";

const HIDE_KEY = "urutau.hideEncryptionNotice";

function wasHidden(): boolean {
  try {
    return localStorage.getItem(HIDE_KEY) !== null;
  } catch {
    return false;
  }
}

/**
 * Tells who already has data here that the database can be encrypted. It only points to
 * Preferences, since turning it on requires saving the recovery key; any answer is for good.
 */
export function EncryptionNotice() {
  const { t } = useTranslation();
  const { state, route, navigate } = useApp();
  const [show, setShow] = useState(false);
  const hasData = (state?.wallets.length ?? 0) > 0;

  useEffect(() => {
    if (!hasData || wasHidden()) return;
    let alive = true;
    api.databaseInfo().then(
      (d) => alive && setShow(!d.encrypted),
      () => undefined,
    );
    return () => {
      alive = false;
    };
  }, [hasData]);

  // In Preferences the option itself is on the screen.
  if (!show || route.kind === "preferences") return null;
  const hide = () => {
    setShow(false);
    try {
      localStorage.setItem(HIDE_KEY, "1");
    } catch {
      /* storage disabled: hidden until the next start */
    }
  };
  return (
    <div className="encryption-notice" role="status">
      <span>
        <strong>{t("crypt.noticeTitle")}</strong> <span className="muted">{t("crypt.noticeText")}</span>
      </span>
      <span className="grow" />
      <button
        className="btn primary"
        onClick={() => {
          hide();
          navigate({ kind: "preferences" });
        }}
      >
        {t("crypt.noticeOpen")}
      </button>
      <button className="btn ghost" onClick={hide}>
        {t("crypt.noticeHide")}
      </button>
    </div>
  );
}
