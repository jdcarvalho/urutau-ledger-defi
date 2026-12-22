import { useTranslation } from "react-i18next";
import { Modal } from "../components/Modal";
import { useApp } from "../store";
import { openProjectPage } from "../updates";

/** The donation checkout at pay.urutau.xyz, in the app's language. */
export function donateUrl(language: string): string {
  return language.startsWith("pt")
    ? "https://pay.urutau.xyz/checkout/?tipo=doacao"
    : "https://pay.urutau.xyz/en/checkout/?tipo=doacao";
}

export function DonateDialog() {
  const { t, i18n } = useTranslation();
  const { closeDialog } = useApp();
  const donate = () => {
    void openProjectPage(donateUrl(i18n.language));
    closeDialog();
  };
  return (
    <Modal
      title={t("donate.title")}
      onClose={closeDialog}
      footer={
        <>
          <span className="grow" />
          <button className="btn" onClick={closeDialog}>
            {t("common.close")}
          </button>
          <button className="btn primary" onClick={donate}>
            {t("donate.button")}
          </button>
        </>
      }
    >
      <p>{t("donate.intro")}</p>
      <ul className="donate-points">
        <li>{t("donate.coins")}</li>
        <li>{t("donate.oneOff")}</li>
        <li>{t("donate.syncCode")}</li>
      </ul>
      <p className="muted small">{t("donate.note")}</p>
    </Modal>
  );
}
