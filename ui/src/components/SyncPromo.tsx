import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { api } from "../api";
import { useApp } from "../store";
import { openProjectPage } from "../updates";

const HIDE_KEY = "urutau.hideSyncPromo";

/** Urutau Sync's page at pay.urutau.xyz, in the app's language. */
export function syncPageUrl(language: string): string {
  return language.startsWith("pt") ? "https://pay.urutau.xyz/" : "https://pay.urutau.xyz/en/";
}

function wasHidden(): boolean {
  try {
    return localStorage.getItem(HIDE_KEY) !== null;
  } catch {
    return false;
  }
}

/** Dashboard invitation to Urutau Sync, for who doesn't use it yet; closing it is for good. */
export function SyncPromo() {
  const { t, i18n } = useTranslation();
  const { navigate } = useApp();
  const [show, setShow] = useState(false);

  useEffect(() => {
    if (wasHidden()) return;
    let alive = true;
    api.urutauSyncStatus().then(
      (s) => alive && setShow(!s.enabled),
      () => undefined,
    );
    return () => {
      alive = false;
    };
  }, []);

  if (!show) return null;
  const hide = () => {
    setShow(false);
    try {
      localStorage.setItem(HIDE_KEY, "1");
    } catch {
      /* storage disabled: hidden until the next visit */
    }
  };
  return (
    <aside className="card urutau-sync sync-promo" aria-labelledby="sync-promo-title">
      <div className="sync-promo-text">
        <h3 className="card-title" id="sync-promo-title">
          {t("sync.title")}
        </h3>
        <p>
          <strong>{t("sync.promo")}.</strong> {t("sync.promoText")}
        </p>
      </div>
      <button className="btn" onClick={() => void openProjectPage(syncPageUrl(i18n.language))}>
        {t("sync.promoLearn")}
      </button>
      <button className="btn primary" onClick={() => navigate({ kind: "preferences" })}>
        {t("sync.promoSubscribe")}
      </button>
      <button
        className="icon-btn"
        aria-label={t("sync.promoHide")}
        title={t("sync.promoHide")}
        onClick={hide}
      >
        ✕
      </button>
    </aside>
  );
}
