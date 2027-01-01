import { useTranslation } from "react-i18next";
import { useApp, useFmt } from "../store";
import { Notice } from "./Notice";

/** Markets that fell below the health factor limit; stays until opened or closed. */
export function HealthFactorBanner() {
  const { t } = useTranslation();
  const { hfLow, dismissHfLow, navigate } = useApp();
  const f = useFmt();
  return (
    <>
      {hfLow.map((a) => (
        <Notice
          key={`${a.accountId}|${a.marketName}`}
          className="hf-banner"
          urgent
          icon="⚠"
          title={t("defi.hfLow", { account: a.label, hf: f.hf(a.healthFactor) })}
          text={t("defi.hfLowText", { market: a.marketName, limit: f.hf(a.limit) })}
          closeLabel={t("common.close")}
          onClose={() => dismissHfLow(a)}
        >
          <button
            className="btn"
            onClick={() => {
              dismissHfLow(a);
              navigate({ kind: "defi", accountId: a.accountId });
            }}
          >
            {t("defi.hfLowOpen")}
          </button>
        </Notice>
      ))}
    </>
  );
}
