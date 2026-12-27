import { useState } from "react";
import { useTranslation } from "react-i18next";
import { api } from "../api";
import type { Wallet } from "../bindings/Wallet";
import { taxReportEnabled } from "../screens/TaxReport";
import { ChainIcon, ChainIcons } from "./ChainIcon";
import { NavIcon } from "./NavIcon";
import { SidebarFrame } from "./SidebarFrame";
import { useApp } from "../store";

interface NavItemProps extends React.ButtonHTMLAttributes<HTMLButtonElement> {
  collapsed: boolean;
  label: string;
  /** All that is left of the item when the sidebar is collapsed; the label becomes its tooltip. */
  icon: React.ReactNode;
  active?: boolean;
  count?: number;
}

function NavItem({
  collapsed,
  label,
  icon,
  active,
  count = 0,
  className = "",
  children,
  ...rest
}: NavItemProps) {
  const name = count > 0 ? `${label} (${count})` : label;
  return (
    <button
      {...rest}
      className={`nav-item ${className} ${active ? "active" : ""}`}
      aria-current={active ? "page" : undefined}
      {...(collapsed ? { "aria-label": name, title: name } : {})}
    >
      {collapsed ? icon : children}
      {count > 0 && <span className="badge count">{count}</span>}
    </button>
  );
}

/** A wallet as an icon: its emoji, or the first letter of its name, over its color. */
function WalletMark({ wallet }: { wallet: Wallet }) {
  return (
    <span
      className="wallet-mark"
      style={{ "--mark": wallet.color } as React.CSSProperties}
      aria-hidden="true"
    >
      {wallet.icon || (Array.from(wallet.name.trim())[0] ?? "?").toUpperCase()}
    </span>
  );
}

/** The first network of an account, with how many more it has. */
function AccountMark({ chains }: { chains: string[] }) {
  if (!chains.length) return <span className="wallet-mark">V3</span>;
  return (
    <span className="account-mark">
      <ChainIcon chain={chains[0]} size={28} />
      {chains.length > 1 && <span className="more">+{chains.length - 1}</span>}
    </span>
  );
}

export function Sidebar() {
  return <SidebarFrame>{(collapsed) => <SidebarItems collapsed={collapsed} />}</SidebarFrame>;
}

function SidebarItems({ collapsed }: { collapsed: boolean }) {
  const { t } = useTranslation();
  const { state, settings, route, navigate, openDialog, run, reload } = useApp();
  const [showArchived, setShowArchived] = useState(false);
  const [dragId, setDragId] = useState<string | null>(null);
  if (!state) return null;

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
      title={draggable && !collapsed ? t("sidebar.reorderHint") : undefined}
    >
      <NavItem
        collapsed={collapsed}
        label={w.name}
        icon={<WalletMark wallet={w} />}
        active={isWallet(w.id)}
        onClick={() => navigate({ kind: "portfolio", walletId: w.id })}
        onDoubleClick={() => openDialog({ kind: "wallet", wallet: w })}
      >
        <span className="dot" style={{ background: w.color }} aria-hidden="true" />
        {w.icon && <span aria-hidden="true">{w.icon}</span>}
        <span className="grow ellipsis">{w.name}</span>
        {w.excludeFromTotal && <span className="badge subtle">∅</span>}
      </NavItem>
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
    <>
      <ul className="nav-list">
        <li>
          <NavItem
            collapsed={collapsed}
            label={t("sidebar.dashboard")}
            icon={<NavIcon name="dashboard" />}
            className="dashboard-link"
            active={isWallet(null)}
            onClick={() => navigate({ kind: "portfolio", walletId: null })}
          >
            <NavIcon name="dashboard" />
            <span className="grow">{t("sidebar.dashboard")}</span>
          </NavItem>
        </li>
      </ul>
      <h3 className="nav-title">{t("sidebar.wallets")}</h3>
      <ul className="nav-list">{active.map((w) => walletItem(w, true))}</ul>
      {archived.length > 0 && !collapsed && (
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
            <NavItem
              collapsed={collapsed}
              label={`${a.label} · Aave V3`}
              icon={<AccountMark chains={a.chains} />}
              active={route.kind === "defi" && route.accountId === a.id}
              onClick={() => navigate({ kind: "defi", accountId: a.id })}
              onDoubleClick={() => openDialog({ kind: "defi", account: a })}
            >
              <ChainIcons chains={a.chains} />
              <span className="badge aave">V3</span>
              <span className="grow ellipsis">{a.label}</span>
            </NavItem>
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
          <NavItem
            collapsed={collapsed}
            label={t("sidebar.newDeposits")}
            icon={<NavIcon name="deposits" />}
            active={route.kind === "deposits"}
            count={state.newDeposits}
            onClick={() => navigate({ kind: "deposits" })}
          >
            <span className="grow">{t("sidebar.newDeposits")}</span>
          </NavItem>
        </li>
        <li>
          <NavItem
            collapsed={collapsed}
            label={t("sidebar.newAave")}
            icon={<NavIcon name="addAccount" />}
            className="add"
            onClick={() => openDialog({ kind: "defi", account: null })}
          >
            + {t("sidebar.newAave")}
          </NavItem>
        </li>
      </ul>

      <div className="sidebar-foot">
        <NavItem
          collapsed={collapsed}
          label={t("sidebar.newWallet")}
          icon={<NavIcon name="addWallet" />}
          className="add"
          onClick={() => openDialog({ kind: "wallet", wallet: null })}
        >
          + {t("sidebar.newWallet")}
        </NavItem>
        {settings && taxReportEnabled(settings) && (
          <NavItem
            collapsed={collapsed}
            label={t("tax.menu")}
            icon={<NavIcon name="tax" />}
            active={route.kind === "tax"}
            onClick={() => navigate({ kind: "tax" })}
          >
            🧾 {t("tax.menu")}
          </NavItem>
        )}
        <NavItem
          collapsed={collapsed}
          label={t("sidebar.preferences")}
          icon={<NavIcon name="preferences" />}
          active={route.kind === "preferences"}
          onClick={() => navigate({ kind: "preferences" })}
        >
          ⚙ {t("sidebar.preferences")}
        </NavItem>
        <NavItem
          collapsed={collapsed}
          label={t("donate.menu")}
          icon={<NavIcon name="donate" />}
          className="donate-link"
          onClick={() => openDialog({ kind: "donate" })}
        >
          ♥ {t("donate.menu")}
        </NavItem>
        {state.appVersion && !collapsed && (
          <span className="app-version muted" title={state.appCommit || undefined}>
            v{state.appVersion}
          </span>
        )}
      </div>
    </>
  );
}
