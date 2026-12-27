import { useState } from "react";
import { useTranslation } from "react-i18next";
import { api } from "../api";
import type { Wallet } from "../bindings/Wallet";
import { taxReportEnabled } from "../screens/TaxReport";
import { ChainIcons } from "./ChainIcon";
import { useApp } from "../store";

export function Sidebar() {
  const { t } = useTranslation();
  const { state, settings, route, navigate, openDialog, run, reload } = useApp();
  const [showArchived, setShowArchived] = useState(false);
  const [dragId, setDragId] = useState<string | null>(null);
  if (!state) return <nav className="sidebar" />;

  const active = state.wallets.filter((w) => !w.archived).sort((a, b) => a.order - b.order);
  const archived = state.wallets.filter((w) => w.archived);
  const isWallet = (id: string | null) => route.kind === "portfolio" && route.walletId === id;

  const onDrop = async (target: Wallet) => {
    if (!dragId || dragId === target.id) return;
    const ids = active.map((w) => w.id).filter((id) => id !== dragId);
    ids.splice(ids.indexOf(target.id), 0, dragId);
    setDragId(null);
    await run(() => api.reorderWallets(ids));
    await reload();
  };

  const walletItem = (w: Wallet, draggable: boolean) => (
    <li
      key={w.id}
      draggable={draggable}
      onDragStart={() => setDragId(w.id)}
      onDragOver={(e) => draggable && e.preventDefault()}
      onDrop={() => void onDrop(w)}
      className={dragId === w.id ? "dragging" : ""}
      title={draggable ? t("sidebar.reorderHint") : undefined}
    >
      <button
        className={`nav-item ${isWallet(w.id) ? "active" : ""}`}
        aria-current={isWallet(w.id) ? "page" : undefined}
        onClick={() => navigate({ kind: "portfolio", walletId: w.id })}
        onDoubleClick={() => openDialog({ kind: "wallet", wallet: w })}
      >
        <span className="dot" style={{ background: w.color }} aria-hidden="true" />
        {w.icon && <span aria-hidden="true">{w.icon}</span>}
        <span className="grow ellipsis">{w.name}</span>
        {w.excludeFromTotal && <span className="badge subtle">∅</span>}
      </button>
      <button
        className="icon-btn nav-edit"
        aria-label={t("sidebar.editWallet", { name: w.name })}
        onClick={() => openDialog({ kind: "wallet", wallet: w })}
      >
        ⋯
      </button>
    </li>
  );

  return (
    <nav className="sidebar" aria-label={t("sidebar.wallets")}>
      <ul className="nav-list">
        <li>
          <button
            className={`nav-item dashboard-link ${isWallet(null) ? "active" : ""}`}
            aria-current={isWallet(null) ? "page" : undefined}
            onClick={() => navigate({ kind: "portfolio", walletId: null })}
          >
            <svg className="nav-icon" viewBox="0 0 16 16" aria-hidden="true">
              <rect x="1.5" y="1.5" width="5.5" height="7" rx="1.2" />
              <rect x="9" y="1.5" width="5.5" height="4" rx="1.2" />
              <rect x="1.5" y="10.5" width="5.5" height="4" rx="1.2" />
              <rect x="9" y="7.5" width="5.5" height="7" rx="1.2" />
            </svg>
            <span className="grow">{t("sidebar.dashboard")}</span>
          </button>
        </li>
      </ul>
      <h3 className="nav-title">{t("sidebar.wallets")}</h3>
      <ul className="nav-list">{active.map((w) => walletItem(w, true))}</ul>
      {archived.length > 0 && (
        <>
          <button
            className="nav-title link"
            onClick={() => setShowArchived((v) => !v)}
            aria-expanded={showArchived}
          >
            {showArchived ? "▾" : "▸"} {t("sidebar.archived")} ({archived.length})
          </button>
          {showArchived && <ul className="nav-list archived">{archived.map((w) => walletItem(w, false))}</ul>}
        </>
      )}

      {/* DeFi groups one block per protocol; Aave is the only one for now. */}
      <h3 className="nav-title">{t("sidebar.defi")}</h3>
      <h4 className="nav-title nav-protocol">{t("sidebar.aave")}</h4>
      <ul className="nav-list nav-protocol-list">
        {state.defiAccounts.map((a) => (
          <li key={a.id}>
            <button
              className={`nav-item ${route.kind === "defi" && route.accountId === a.id ? "active" : ""}`}
              onClick={() => navigate({ kind: "defi", accountId: a.id })}
              onDoubleClick={() => openDialog({ kind: "defi", account: a })}
            >
              <ChainIcons chains={a.chains} />
              <span className="badge aave">V3</span>
              <span className="grow ellipsis">{a.label}</span>
            </button>
            <button
              className="icon-btn nav-edit"
              aria-label={t("sidebar.editAave", { name: a.label })}
              onClick={() => openDialog({ kind: "defi", account: a })}
            >
              ⋯
            </button>
          </li>
        ))}
        <li>
          <button
            className={`nav-item ${route.kind === "deposits" ? "active" : ""}`}
            onClick={() => navigate({ kind: "deposits" })}
          >
            <span className="grow">{t("sidebar.newDeposits")}</span>
            {state.newDeposits > 0 && <span className="badge count">{state.newDeposits}</span>}
          </button>
        </li>
        <li>
          <button className="nav-item add" onClick={() => openDialog({ kind: "defi", account: null })}>
            + {t("sidebar.newAave")}
          </button>
        </li>
      </ul>

      <div className="sidebar-foot">
        <button className="nav-item add" onClick={() => openDialog({ kind: "wallet", wallet: null })}>
          + {t("sidebar.newWallet")}
        </button>
        {settings && taxReportEnabled(settings) && (
          <button
            className={`nav-item ${route.kind === "tax" ? "active" : ""}`}
            aria-current={route.kind === "tax" ? "page" : undefined}
            onClick={() => navigate({ kind: "tax" })}
          >
            🧾 {t("tax.menu")}
          </button>
        )}
        <button
          className={`nav-item ${route.kind === "preferences" ? "active" : ""}`}
          onClick={() => navigate({ kind: "preferences" })}
        >
          ⚙ {t("sidebar.preferences")}
        </button>
        <button className="nav-item donate-link" onClick={() => openDialog({ kind: "donate" })}>
          ♥ {t("donate.menu")}
        </button>
        {state?.appVersion && (
          <span className="app-version muted" title={state.appCommit || undefined}>
            v{state.appVersion}
          </span>
        )}
      </div>
    </nav>
  );
}
