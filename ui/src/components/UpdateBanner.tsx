import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { api } from "../api";
import { onBackendEvent } from "../events";
import { useApp } from "../store";
import { downloadPageUrl, openProjectPage, skippedVersion, skipVersion, type UpdateInfo } from "../updates";

type Progress = { downloaded: number; total: number | null };

/** First automatic check a few seconds after start, then every few hours (longer than the
 *  backend keeps its last answer, so each one really asks GitHub).
 *  Installing only happens when the person clicks "Update now"; the download page stays as the
 *  alternative when the release has no updater packages or the install fails. */
const FIRST_CHECK_MS = 4000;
const EVERY_MS = 3 * 60 * 60 * 1000;

export function UpdateBanner() {
  const { t } = useTranslation();
  const { settings } = useApp();
  const [info, setInfo] = useState<UpdateInfo | null>(null);
  const [hidden, setHidden] = useState(false);
  const [phase, setPhase] = useState<"idle" | "downloading" | "restarting" | "failed">("idle");
  const [percent, setPercent] = useState<number | null>(null);
  const enabled = settings?.checkUpdates ?? false;

  useEffect(() => {
    if (!enabled) {
      setInfo(null);
      return;
    }
    let alive = true;
    const run = () =>
      api
        .checkForUpdate(false)
        .then((i) => alive && setInfo(i))
        .catch(() => {
          /* offline or rate-limited: try again later */
        });
    const first = setTimeout(run, FIRST_CHECK_MS);
    const every = setInterval(run, EVERY_MS);
    return () => {
      alive = false;
      clearTimeout(first);
      clearInterval(every);
    };
  }, [enabled]);

  const install = async () => {
    setPhase("downloading");
    setPercent(null);
    const off = onBackendEvent<Progress>("update-progress", ({ downloaded, total }) => {
      if (total) setPercent(Math.min(100, Math.round((downloaded / total) * 100)));
    });
    try {
      await api.installUpdate();
      // The backend restarts the app (on Windows the installer has already taken over).
      setPhase("restarting");
    } catch {
      setPhase("failed");
    } finally {
      off();
    }
  };

  if (!info || hidden || skippedVersion() === info.version) return null;
  if (phase === "downloading" || phase === "restarting") {
    return (
      <div className="update-banner" role="status" aria-live="polite">
        <strong>
          {phase === "restarting"
            ? t("update.restarting")
            : percent === null
              ? t("update.downloading")
              : t("update.downloadingPct", { pct: percent })}
        </strong>
      </div>
    );
  }
  const canInstall = info.canInstall && phase !== "failed";
  return (
    <div className="update-banner" role="status">
      <span>
        <strong>{t("update.available", { version: info.version })}</strong>{" "}
        <span className="muted">
          {phase === "failed" ? t("update.installFailed") : t("update.current", { version: info.current })}
        </span>
      </span>
      <span className="grow" />
      {canInstall && (
        <button className="btn primary" onClick={() => void install()}>
          {t("update.install")}
        </button>
      )}
      <button
        className={canInstall ? "btn" : "btn primary"}
        onClick={() => void openProjectPage(downloadPageUrl(settings?.language))}
      >
        {t("update.download")}
      </button>
      <button className="btn" onClick={() => void openProjectPage(info.url)}>
        {t("update.whatsNew")}
      </button>
      <button className="btn ghost" onClick={() => setHidden(true)}>
        {t("update.later")}
      </button>
      <button
        className="btn ghost"
        onClick={() => {
          skipVersion(info.version);
          setHidden(true);
        }}
      >
        {t("update.skip")}
      </button>
    </div>
  );
}
