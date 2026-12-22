import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { api } from "../api";
import type { DefiPositionView } from "../bindings/DefiPositionView";
import type { MarketState } from "../bindings/MarketState";
import type { ReservePosition } from "../bindings/ReservePosition";
import * as D from "../lib/decimal";
import { leverageView } from "../lib/leverage";
import { useApp, useFmt } from "../store";
import { ChainIcon } from "./ChainIcon";

/** The collateral that weighs most on a market: its price is the one that moves the position. */
function mainCollateral(view: DefiPositionView, m: MarketState): ReservePosition | null {
  const rows = (view.snapshot?.supplies ?? []).filter(
    (s) => s.chain === m.chain && s.market === m.market && s.isCollateral && D.sign(s.usd) > 0,
  );
  return rows.reduce<ReservePosition | null>(
    (best, s) => (!best || D.cmp(s.usd, best.usd) > 0 ? s : best),
    null,
  );
}

/**
 * Dashboard: one line per Aave market with debt, with what decides the risk at a glance. The
 * liquidation price supposes only the main collateral moves and the debt is in stablecoins.
 */
export function AaveOverview() {
  const { t } = useTranslation();
  const { state, version, settings, navigate } = useApp();
  const f = useFmt();
  const [views, setViews] = useState<DefiPositionView[] | null>(null);
  const accounts = state?.defiAccounts ?? [];
  const ids = accounts.map((a) => a.id).join(",");

  useEffect(() => {
    let alive = true;
    if (!ids) return;
    Promise.all(ids.split(",").map((id) => api.getDefiPosition(id).catch(() => null)))
      .then((all) => alive && setViews(all.filter((v): v is DefiPositionView => v !== null)))
      .catch(() => alive && setViews([]));
    return () => {
      alive = false;
    };
  }, [ids, version]);

  if (!accounts.length) return null;
  const limit = settings?.healthFactorAlert ?? "1.5";

  const rows = (views ?? []).flatMap((v) =>
    (v.snapshot?.markets ?? []).map((m) => ({ v, m, lev: leverageView(lvInput(m)) })),
  );

  return (
    <section className="card aave-overview" aria-label={t("dashboard.aave")}>
      <h3 className="card-title">{t("dashboard.aave")}</h3>
      {!views ? (
        <p className="muted small">{t("common.loading")}</p>
      ) : rows.length === 0 ? (
        <p className="muted small">{t("dashboard.noAave")}</p>
      ) : (
        <div className="aave-rows">
          {rows.map(({ v, m, lev }) => {
            const hf = m.healthFactor;
            const alert = hf != null && D.isDecimal(hf) && D.cmp(hf, limit) < 0;
            const main = mainCollateral(v, m);
            const drop = lev?.dropToLiquidation ?? null;
            const liqPrice =
              main && drop ? D.mul(main.usdPerToken, D.sub("1", D.div(drop, "100") ?? "0")) : null;
            return (
              <button
                key={`${v.account.id}|${m.chain}|${m.market}`}
                className={`aave-row${alert ? " alert" : ""}`}
                onClick={() => navigate({ kind: "defi", accountId: v.account.id })}
              >
                <span className="aave-name">
                  <strong className="ellipsis aave-title">
                    <ChainIcon chain={m.chain} size={18} /> {v.account.label}
                  </strong>
                  <small className="muted ellipsis">
                    {m.marketName} · {t(`defi.chainNames.${m.chain}`, m.chain)}
                  </small>
                </span>
                <span className="aave-cell">
                  <small className="muted">{t("defi.healthFactor")}</small>
                  <span className={`num aave-hf${alert ? " down" : ""}`}>
                    {hf && D.isDecimal(hf) ? f.num(hf, 2) : "∞"}
                  </span>
                </span>
                <span className="aave-cell">
                  <small className="muted">{t("defi.plan.title")}</small>
                  <span className="num">{lev?.leverage ? `${f.num(lev.leverage, 2)}x` : "—"}</span>
                </span>
                <span className="aave-cell">
                  <small className="muted">{t("defi.plan.dropToLiq")}</small>
                  <span className="num">{drop ? f.share(drop) : "—"}</span>
                </span>
                <span className="aave-cell">
                  <small className="muted">
                    {main ? t("dashboard.priceOf", { asset: main.asset }) : t("dashboard.price")}
                  </small>
                  <span className="num">{main ? f.price(main.usdPerToken, "USD") : "—"}</span>
                </span>
                <span className="aave-cell">
                  <small className="muted">{t("dashboard.liqPrice")}</small>
                  <span className={`num${alert ? " down" : ""}`}>
                    {liqPrice ? f.price(liqPrice, "USD") : "—"}
                  </span>
                </span>
                <span className="aave-cell">
                  <small className="muted">{t("defi.netWorth")}</small>
                  <span className="num">{f.fiat(m.netWorthUsd, "USD")}</span>
                </span>
              </button>
            );
          })}
        </div>
      )}
      <p className="muted small">{t("dashboard.liqHint")}</p>
    </section>
  );
}

function lvInput(m: MarketState) {
  return {
    collateralUsd: m.totalCollateralUsd,
    debtUsd: m.totalDebtUsd,
    liquidationThreshold: m.liquidationThreshold,
    target: null,
    reserveUsd: null,
  };
}
