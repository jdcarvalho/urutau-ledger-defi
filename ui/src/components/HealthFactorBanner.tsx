import { useTranslation } from "react-i18next";
import { useApp, useFmt } from "../store";

/** Markets that fell below the health factor limit; stays until opened or closed. */
export function HealthFactorBanner() {
  const { t } = useTranslation();
  const { hfLow, dismissHfLow, navigate } = useApp();
  const f = useFmt();
  return (
    <>
      {hfLow.map((a) => (
        <div key={`${a.accountId}|${a.marketName}`} className="update-banner hf-banner" role="alert">
          <span>
            <strong>{t("defi.hfLow", { account: a.label, hf: f.hf(a.healthFactor) })}</strong>{" "}
            <span className="muted">
              {t("defi.hfLowText", { market: a.marketName, limit: f.hf(a.limit) })}
            </span>
          </span>
          <span className="grow" />
          <button
            className="btn primary"
            onClick={() => {
              dismissHfLow(a);
              navigate({ kind: "defi", accountId: a.accountId });
            }}
          >
            {t("defi.hfLowOpen")}
          </button>
          <button className="btn ghost" onClick={() => dismissHfLow(a)}>
            {t("common.close")}
          </button>
        </div>
      ))}
    </>
  );
}
