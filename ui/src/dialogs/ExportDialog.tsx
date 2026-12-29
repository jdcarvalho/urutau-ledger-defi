import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { api } from "../api";
import { Modal } from "../components/Modal";
import { pickJsonToSave } from "../files";
import { useApp } from "../store";

function slug(s: string) {
  return s
    .normalize("NFD")
    .replace(/[̀-ͯ]/g, "")
    .replace(/[^a-zA-Z0-9]+/g, "-")
    .toLowerCase();
}

export function ExportDialog() {
  const { t } = useTranslation();
  const { closeDialog, route, state, run, toast } = useApp();
  const walletId = route.kind === "portfolio" ? route.walletId : null;
  const wallet = walletId ? state?.wallets.find((w) => w.id === walletId) : null;
  const [scope, setScope] = useState<"all" | "wallet">("all");
  const [encrypted, setEncrypted] = useState(false);
  useEffect(() => {
    api.databaseInfo().then(
      (d) => setEncrypted(d.encrypted),
      () => undefined,
    );
  }, []);

  const doExport = async () => {
    const date = new Date().toISOString().slice(0, 10);
    const name =
      scope === "wallet" && wallet ? `portfolio-${slug(wallet.name)}-${date}.json` : `portfolio-${date}.json`;
    const path = await pickJsonToSave(name);
    if (!path) return;
    const saved = await run(() => api.exportJson(path, scope === "wallet" && wallet ? wallet.id : null));
    if (saved) {
      toast(t("io.exported", { path: saved }), "success");
      closeDialog();
    }
  };

  return (
    <Modal
      title={t("io.exportTitle")}
      onClose={closeDialog}
      footer={
        <>
          <span className="grow" />
          <button className="btn" onClick={closeDialog}>
            {t("common.cancel")}
          </button>
          <button className="btn primary" onClick={() => void doExport()}>
            {t("toolbar.export")}
          </button>
        </>
      }
    >
      <fieldset className="field">
        <label className="radio">
          <input type="radio" name="scope" checked={scope === "all"} onChange={() => setScope("all")} />
          {t("io.exportAll")}
        </label>
        {wallet && (
          <label className="radio">
            <input
              type="radio"
              name="scope"
              checked={scope === "wallet"}
              onChange={() => setScope("wallet")}
            />
            {t("io.exportWallet", { name: wallet.name })}
          </label>
        )}
      </fieldset>
      {encrypted && <p className="callout">{t("io.exportPlain")}</p>}
    </Modal>
  );
}
