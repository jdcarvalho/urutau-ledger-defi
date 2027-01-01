import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { DatabaseGate } from "./components/DatabaseGate";
import { EncryptionNotice } from "./components/EncryptionNotice";
import { HealthFactorBanner } from "./components/HealthFactorBanner";
import { LockGate } from "./components/LockGate";
import { Sidebar } from "./components/Sidebar";
import { Toasts } from "./components/Toasts";
import { Toolbar } from "./components/Toolbar";
import { DonateDialog } from "./dialogs/DonateDialog";
import { UpdateBanner } from "./components/UpdateBanner";
import { DefiAccountDialog } from "./dialogs/DefiAccountDialog";
import { ExportDialog } from "./dialogs/ExportDialog";
import { ImportSheet } from "./dialogs/ImportSheet";
import { CmcImportSheet } from "./dialogs/CmcImportSheet";
import { TransactionSheet } from "./dialogs/TransactionSheet";
import { WalletDialog } from "./dialogs/WalletDialog";
import { onJsonDrop } from "./files";
import { isTauri } from "./invoke";
import { AssetDetail } from "./screens/AssetDetail";
import { DefiPosition } from "./screens/DefiPosition";
import { NewDeposits } from "./screens/NewDeposits";
import { PortfolioScreen } from "./screens/PortfolioScreen";
import { FirstRun } from "./screens/FirstRun";
import { Preferences } from "./screens/Preferences";
import { TaxReport } from "./screens/TaxReport";
import { useShortcuts } from "./shortcuts";
import { AppProvider, useApp } from "./store";

function Dialogs() {
  const { dialog } = useApp();
  if (!dialog) return null;
  switch (dialog.kind) {
    case "wallet":
      return <WalletDialog key={dialog.wallet?.id ?? "new"} wallet={dialog.wallet} />;
    case "tx":
      return <TransactionSheet opts={dialog.opts} />;
    case "import":
      return <ImportSheet key={dialog.path ?? "pick"} initialPath={dialog.path} />;
    case "cmc":
      return <CmcImportSheet walletId={dialog.walletId} />;
    case "export":
      return <ExportDialog />;
    case "defi":
      return <DefiAccountDialog account={dialog.account} />;
    case "donate":
      return <DonateDialog />;
  }
}

function Main() {
  const { route, state } = useApp();
  const { t } = useTranslation();
  if (!state) return <p className="muted pad">{t("app.loading")}</p>;
  switch (route.kind) {
    case "portfolio":
      return <PortfolioScreen walletId={route.walletId} />;
    case "asset":
      return <AssetDetail route={route} />;
    case "defi":
      return <DefiPosition key={route.accountId} accountId={route.accountId} />;
    case "deposits":
      return <NewDeposits />;
    case "tax":
      return <TaxReport />;
    case "preferences":
      return <Preferences />;
  }
}

function Shell() {
  const { t } = useTranslation();
  const { openDialog, settings } = useApp();
  const [dragging, setDragging] = useState(false);
  useShortcuts();

  // .json dropped on the window → import preview (Tauri provides real file paths).
  useEffect(() => {
    let off: (() => void) | undefined;
    let cancelled = false;
    void onJsonDrop((path) => openDialog({ kind: "import", path })).then((u) => {
      if (cancelled) u();
      else off = u;
    });
    return () => {
      cancelled = true;
      off?.();
    };
  }, [openDialog]);

  return (
    <div
      className="app"
      onDragOver={(e) => {
        if (!isTauri() && e.dataTransfer.types.includes("Files")) {
          e.preventDefault();
          setDragging(true);
        }
      }}
      onDragLeave={() => setDragging(false)}
      onDrop={(e) => {
        if (isTauri()) return;
        e.preventDefault();
        setDragging(false);
        const file = Array.from(e.dataTransfer.files).find((f) => f.name.toLowerCase().endsWith(".json"));
        if (file) openDialog({ kind: "import", path: `/mock/${file.name}` });
      }}
    >
      <Toolbar />
      <div className="layout">
        <Sidebar />
        <main className="main" id="main">
          <HealthFactorBanner />
          <UpdateBanner />
          <EncryptionNotice />
          <Main />
          <footer className="source muted small">
            {t("prefs.provider")}: {settings?.provider === "coinmarketcap" ? "CoinMarketCap" : "CoinGecko"} ·
            Aave V3 (AaveKit)
          </footer>
        </main>
      </div>
      {dragging && <div className="drop-overlay">{t("io.dropHint")}</div>}
      <Dialogs />
      <Toasts />
    </div>
  );
}

/** A fresh install starts with the first-run setup; after that, the app (behind the lock). */
function Gate() {
  const { settings } = useApp();
  if (settings && !settings.onboarded) return <FirstRun />;
  return (
    <LockGate>
      <Shell />
    </LockGate>
  );
}

export default function App() {
  return (
    <DatabaseGate>
      <AppProvider>
        <Gate />
      </AppProvider>
    </DatabaseGate>
  );
}
