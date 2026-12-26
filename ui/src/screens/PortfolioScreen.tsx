import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { api } from "../api";
import type { PortfolioView } from "../bindings/PortfolioView";
import type { RebalanceView } from "../bindings/RebalanceView";
import { AaveOverview } from "../components/AaveOverview";
import { AllocationDonut } from "../components/AllocationDonut";
import { EmptyState } from "../components/EmptyState";
import { MissionCard } from "../components/MissionCard";
import { PositionsTable } from "../components/PositionsTable";
import { CashBar, RebalanceCard } from "../components/Rebalance";
import { SummaryCard } from "../components/SummaryCard";
import { SyncPromo } from "../components/SyncPromo";
import { errorText } from "../errors";
import { useApp } from "../store";

export function PortfolioScreen({ walletId }: { walletId: string | null }) {
  const { t } = useTranslation();
  const { state, version, navigate, openDialog, reload, toast } = useApp();
  const [view, setView] = useState<PortfolioView | null>(null);
  const [rebalance, setRebalance] = useState<RebalanceView | null>(null);
  const wallet = walletId ? state?.wallets.find((w) => w.id === walletId) : null;

  useEffect(() => {
    let alive = true;
    api
      .getPortfolioView(walletId)
      .then((v) => alive && setView(v))
      .catch((e) => toast(errorText(e), "error"));
    if (walletId) {
      api
        .getRebalance(walletId)
        .then((r) => alive && setRebalance(r))
        .catch(() => alive && setRebalance(null));
    } else setRebalance(null);
    return () => {
      alive = false;
    };
  }, [walletId, version, toast]);

  if (state && state.wallets.length === 0 && state.defiAccounts.length === 0) return <EmptyState />;
  if (!view) return <p className="muted pad">{t("common.loading")}</p>;

  return (
    <div className="portfolio">
      <div className="screen-head">
        <h2>
          {wallet ? (
            <>
              <span className="dot" style={{ background: wallet.color }} aria-hidden="true" /> {wallet.icon}{" "}
              {wallet.name}
            </>
          ) : (
            t("sidebar.dashboard")
          )}
        </h2>
        {wallet && (
          <button className="btn ghost" onClick={() => openDialog({ kind: "wallet", wallet })}>
            {t("common.edit")}
          </button>
        )}
      </div>
      {wallet?.description && <p className="muted">{wallet.description}</p>}
      {!wallet && <SyncPromo />}
      <SummaryCard summary={view.summary} />
      {!wallet && <AaveOverview />}
      {!wallet && <h3 className="section-title">{t("dashboard.wallets")}</h3>}
      {wallet && view.btcMission && (
        <MissionCard mission={view.btcMission} onEdit={() => openDialog({ kind: "wallet", wallet })} />
      )}
      {wallet && (
        <div className="card cash-card">
          {rebalance?.status ? (
            <CashBar status={rebalance.status} />
          ) : (
            <p className="muted">
              {t("cash.noTarget")}{" "}
              <button className="link" onClick={() => openDialog({ kind: "wallet", wallet })}>
                {t("cash.configure")}
              </button>
            </p>
          )}
        </div>
      )}
      {wallet && rebalance && (
        <RebalanceCard view={rebalance} walletName={wallet.name} onChanged={() => void reload()} />
      )}
      <div className="portfolio-grid">
        <PositionsTable
          rows={view.rows}
          onOpen={(r) =>
            navigate({
              kind: "asset",
              key: r.key,
              assetIds: r.assetIds,
              coinId: r.coinId,
              symbol: r.symbol,
              walletId,
            })
          }
        />
        <AllocationDonut slices={view.allocation} />
      </div>
    </div>
  );
}
