// Contract between the UI and the Tauri commands (src-tauri/src/commands.rs).
// Every command name below is implemented in Rust with the same snake_case name;
// arguments are passed as camelCase keys (Tauri converts them).
import { invoke } from "./invoke";
import type { AppState } from "./bindings/AppState";
import type { Asset } from "./bindings/Asset";
import type { AssetInput } from "./bindings/AssetInput";
import type { DatabaseInfo } from "./bindings/DatabaseInfo";
import type { DatabaseStatus } from "./bindings/DatabaseStatus";
import type { BackupInfo } from "./bindings/BackupInfo";
import type { BuySimulation } from "./bindings/BuySimulation";
import type { CatalogCoin } from "./bindings/CatalogCoin";
import type { CandleInterval } from "./bindings/CandleInterval";
import type { CandleSeries } from "./bindings/CandleSeries";
import type { ChartDrawing } from "./bindings/ChartDrawing";
import type { ClassifyInput } from "./bindings/ClassifyInput";
import type { CmcChoice } from "./bindings/CmcChoice";
import type { CmcImportResult } from "./bindings/CmcImportResult";
import type { CmcPreview } from "./bindings/CmcPreview";
import type { DefiAccount } from "./bindings/DefiAccount";
import type { DefiAccountInput } from "./bindings/DefiAccountInput";
import type { DefiLeveragePlanInput } from "./bindings/DefiLeveragePlanInput";
import type { DefiEvent } from "./bindings/DefiEvent";
import type { DefiProbe } from "./bindings/DefiProbe";
import type { DefiPositionView } from "./bindings/DefiPositionView";
import type { ImportMode } from "./bindings/ImportMode";
import type { TaxReportBr } from "./bindings/TaxReportBr";
import type { ImportPreview } from "./bindings/ImportPreview";
import type { ImportResult } from "./bindings/ImportResult";
import type { PortfolioView } from "./bindings/PortfolioView";
import type { PositionStats } from "./bindings/PositionStats";
import type { ProjectWithdrawInput } from "./bindings/ProjectWithdrawInput";
import type { ProjectWithdrawResult } from "./bindings/ProjectWithdrawResult";
import type { RebalanceDismissal } from "./bindings/RebalanceDismissal";
import type { RebalanceView } from "./bindings/RebalanceView";
import type { ReconciliationLine } from "./bindings/ReconciliationLine";
import type { RefreshResult } from "./bindings/RefreshResult";
import type { Settings } from "./bindings/Settings";
import type { SimulateBuyInput } from "./bindings/SimulateBuyInput";
import type { SyncResult } from "./bindings/SyncResult";
import type { Transaction } from "./bindings/Transaction";
import type { TransactionInput } from "./bindings/TransactionInput";
import type { TransferInput } from "./bindings/TransferInput";
import type { SwapInput } from "./bindings/SwapInput";
import type { PriceQuery } from "./bindings/PriceQuery";
import type { UpdateInfo } from "./bindings/UpdateInfo";
import type { UrutauSyncLink } from "./bindings/UrutauSyncLink";
import type { UrutauSyncPhones } from "./bindings/UrutauSyncPhones";
import type { UrutauSyncRun } from "./bindings/UrutauSyncRun";
import type { UrutauSyncStatus } from "./bindings/UrutauSyncStatus";
import type { Wallet } from "./bindings/Wallet";
import type { WalletInput } from "./bindings/WalletInput";

export const api = {
  // State
  getState: () => invoke<AppState>("get_state"),
  getPortfolioView: (walletId: string | null) => invoke<PortfolioView>("get_portfolio_view", { walletId }),

  // Wallets (RF1)
  createWallet: (input: WalletInput) => invoke<Wallet>("create_wallet", { input }),
  updateWallet: (wallet: Wallet) => invoke<Wallet>("update_wallet", { wallet }),
  deleteWallet: (id: string) => invoke<void>("delete_wallet", { id }),
  reorderWallets: (ids: string[]) => invoke<void>("reorder_wallets", { ids }),

  // Assets & transactions (RF2)
  addAsset: (input: AssetInput) => invoke<Asset>("add_asset", { input }),
  updateAsset: (asset: Asset) => invoke<Asset>("update_asset", { asset }),
  deleteAsset: (id: string) => invoke<void>("delete_asset", { id }),
  listTransactions: (assetIds: string[]) => invoke<Transaction[]>("list_transactions", { assetIds }),
  saveTransaction: (input: TransactionInput) => invoke<Transaction>("save_transaction", { input }),
  deleteTransaction: (id: string) => invoke<void>("delete_transaction", { id }),
  transfer: (input: TransferInput) => invoke<Transaction[]>("transfer", { input }),
  swap: (input: SwapInput) => invoke<Transaction[]>("swap", { input }),
  priceQuote: (query: PriceQuery) => invoke<string | null>("price_quote", { query }),
  taxReportBr: (year: number) => invoke<TaxReportBr>("tax_report_br", { year }),
  exportTaxReportBr: (year: number, path: string) => invoke<string>("export_tax_report_br", { year, path }),
  simulateBuy: (input: SimulateBuyInput) => invoke<BuySimulation | null>("simulate_buy", { input }),
  getPosition: (assetId: string) => invoke<PositionStats>("get_position", { assetId }),

  // Quotes (RF3)
  refreshQuotes: (force: boolean) => invoke<RefreshResult>("refresh_quotes", { force }),
  searchCatalog: (query: string) => invoke<CatalogCoin[]>("search_catalog", { query }),
  fetchQuote: (coinId: string, symbol: string) => invoke<boolean>("fetch_quote", { coinId, symbol }),
  /**
   * Candles for the asset chart; `before` (ISO time) asks for the ones that opened earlier and
   * `fresh` for the current price, after a quote refresh.
   */
  getCandles: (
    coinId: string,
    symbol: string,
    interval: CandleInterval,
    before: string | null,
    inBase: boolean,
    fresh = false,
  ) => invoke<CandleSeries>("get_candles", { coinId, symbol, interval, before, inBase, fresh }),
  getChartIndicators: () => invoke<Record<string, unknown>>("get_chart_indicators"),
  saveChartIndicators: (changes: Record<string, unknown>) =>
    invoke<void>("save_chart_indicators", { changes }),
  listDrawings: (coinId: string) => invoke<ChartDrawing[]>("list_drawings", { coinId }),
  saveDrawing: (drawing: ChartDrawing) => invoke<void>("save_drawing", { drawing }),
  deleteDrawing: (id: string) => invoke<void>("delete_drawing", { id }),

  // Rebalancing (RF8)
  getRebalance: (walletId: string) => invoke<RebalanceView>("get_rebalance", { walletId }),
  applyRebalance: (walletId: string) => invoke<Transaction[]>("apply_rebalance", { walletId }),
  dismissRebalance: (walletId: string, mode: RebalanceDismissal) =>
    invoke<void>("dismiss_rebalance", { walletId, mode }),

  // JSON (RF5) — paths come from the system file dialog (@tauri-apps/plugin-dialog)
  exportJson: (path: string, walletId: string | null) => invoke<string>("export_json", { path, walletId }),
  previewImport: (path: string) => invoke<ImportPreview>("preview_import", { path }),
  applyImport: (path: string, mode: ImportMode) => invoke<ImportResult>("apply_import", { path, mode }),
  listBackups: () => invoke<BackupInfo[]>("list_backups"),
  // CoinMarketCap transaction history (CSV) into an existing wallet
  previewCmcImport: (path: string, walletId: string) =>
    invoke<CmcPreview>("preview_cmc_import", { path, walletId }),
  applyCmcImport: (path: string, walletId: string, choices: CmcChoice[]) =>
    invoke<CmcImportResult>("apply_cmc_import", { path, walletId, choices }),
  // SQLite database location (Preferences)
  databaseInfo: () => invoke<DatabaseInfo>("database_info"),
  moveDatabase: (destDir: string) => invoke<DatabaseInfo>("move_database", { destDir }),
  // Database encryption. The first three are the only commands that work with the database closed.
  databaseStatus: () => invoke<DatabaseStatus>("database_status"),
  /** With neither, uses the key in the system vault. */
  openDatabase: (password: string | null, recoveryKey: string | null) =>
    invoke<DatabaseStatus>("open_database", { password, recoveryKey }),
  /** Another folder's database instead of the one that doesn't open; `create` makes a new one. */
  useOtherDatabase: (dir: string, create: boolean) =>
    invoke<DatabaseStatus>("use_other_database", { dir, create }),
  /** A recovery key to show; nothing is stored until `encryptDatabase`. */
  newDatabaseKey: () => invoke<string>("new_database_key"),
  saveDatabaseKey: (path: string, recoveryKey: string) =>
    invoke<void>("save_database_key", { path, recoveryKey }),
  encryptDatabase: (recoveryKey: string, password: string | null) =>
    invoke<DatabaseInfo>("encrypt_database", { recoveryKey, password }),
  // These three ask the system authentication first.
  decryptDatabase: () => invoke<DatabaseInfo>("decrypt_database"),
  /** null goes back to the key in the system vault. */
  setDatabasePassword: (password: string | null) =>
    invoke<DatabaseInfo>("set_database_password", { password }),
  databaseRecoveryKey: () => invoke<string>("database_recovery_key"),
  deletePlainBackups: () => invoke<number>("delete_plain_backups"),
  /** `recoveryKey` is for a backup made with another key (`db.backup_key_needed`). */
  restoreBackup: (path: string, recoveryKey: string | null) =>
    invoke<void>("restore_backup", { path, recoveryKey }),
  /** File opened by double-click before the UI was listening (consumed once). */
  takePendingFile: () => invoke<string | null>("take_pending_file"),

  // App lock (system authentication to show the app)
  lockStatus: () => invoke<boolean>("lock_status"),
  appAway: () => invoke<void>("app_away"),
  appBack: () => invoke<boolean>("app_back"),
  authenticateUser: () => invoke<void>("authenticate_user"),
  lockNow: () => invoke<void>("lock_now"),

  // Preferences (RF6)
  saveSettings: (settings: Settings) => invoke<Settings>("save_settings", { settings }),
  setApiKey: (provider: string, key: string | null) => invoke<void>("set_api_key", { provider, key }),
  hasApiKey: (provider: string) => invoke<boolean>("has_api_key", { provider }),

  // Aave (RF7)
  saveDefiAccount: (input: DefiAccountInput) => invoke<DefiAccount>("save_defi_account", { input }),
  setDefiLeveragePlan: (input: DefiLeveragePlanInput) =>
    invoke<DefiAccount>("set_defi_leverage_plan", { input }),
  probeDefiAccount: (address: string, chains: string[]) =>
    invoke<DefiProbe>("probe_defi_account", { address, chains }),
  deleteDefiAccount: (id: string) => invoke<void>("delete_defi_account", { id }),
  syncDefi: (accountId: string) => invoke<SyncResult>("sync_defi", { accountId }),
  getDefiPosition: (accountId: string) => invoke<DefiPositionView>("get_defi_position", { accountId }),
  classifyEvent: (input: ClassifyInput) => invoke<DefiEvent>("classify_event", { input }),
  setEventsIgnored: (eventIds: string[], ignored: boolean) =>
    invoke<number>("set_events_ignored", { eventIds, ignored }),
  listNewDeposits: () => invoke<DefiEvent[]>("list_new_deposits"),
  projectWithdraw: (input: ProjectWithdrawInput) =>
    invoke<ProjectWithdrawResult>("project_withdraw", { input }),
  createAdjustment: (accountId: string, line: ReconciliationLine) =>
    invoke<DefiEvent>("create_adjustment", { accountId, line }),

  // Urutau Sync: end-to-end encrypted sync through the service, by annual subscription.
  urutauSyncStatus: () => invoke<UrutauSyncStatus>("urutau_sync_status"),
  /** Twelve new words to show; nothing is stored until `urutauSyncSubscribe`. */
  urutauSyncNewKey: () => invoke<string>("urutau_sync_new_key"),
  /** First computer: creates the anonymous account with the key wrapped by the recovery key. */
  urutauSyncSubscribe: (recoveryKey: string) =>
    invoke<UrutauSyncStatus>("urutau_sync_subscribe", { recoveryKey }),
  /** Another computer: joins the account with its number and the recovery key. */
  urutauSyncJoin: (account: string, recoveryKey: string) =>
    invoke<UrutauSyncStatus>("urutau_sync_join", { account, recoveryKey }),
  /** Opens the payment page of this computer's account in the browser. */
  urutauSyncPay: (lang: string) => invoke<void>("urutau_sync_pay", { lang }),
  urutauSyncNow: () => invoke<UrutauSyncRun>("urutau_sync_now"),
  urutauSyncDisable: () => invoke<UrutauSyncStatus>("urutau_sync_disable"),
  /** Phones and browsers linked to the account, which only read, and whether linking is offered. */
  urutauSyncPhones: () => invoke<UrutauSyncPhones>("urutau_sync_phones"),
  /** A one-time code; the phone shows up in the list with the same id once it used it. */
  urutauSyncLinkPhone: () => invoke<UrutauSyncLink>("urutau_sync_link_phone"),
  urutauSyncUnlinkPhone: (id: string) => invoke<void>("urutau_sync_unlink_phone", { id }),
  /** Erases the account from the service, for every computer; the local data stays. */
  urutauSyncDeleteAccount: () => invoke<UrutauSyncStatus>("urutau_sync_delete_account"),

  // Updates: latest published release newer than this app (null when up to date or turned off).
  checkForUpdate: (force: boolean) => invoke<UpdateInfo | null>("check_for_update", { force }),
  /** Downloads, verifies and installs the newer release, then restarts (only when `canInstall`). */
  installUpdate: () => invoke<void>("install_update"),
  /** Opens one of the project's pages (repository, release notes, download page) in the browser. */
  openExternal: (url: string) => invoke<void>("open_external", { url }),
};

// Backend → UI events (listen with @tauri-apps/api/event):
//   "quotes-updated"   payload: RefreshResult   (manual, automatic or tray refresh)
//   "defi-synced"      payload: { accountId: string, result: SyncResult }
//   "urutau-synced"    payload: { status: UrutauSyncStatus | null, run: UrutauSyncRun | null }
//   "rebalance-suggested" payload: { walletId: string }
//   "update-progress"  payload: { downloaded: number, total: number | null } (bytes, while installing an update)
//   "menu"             payload: "new-wallet" | "new-transaction" | "refresh" | "export" | "import" | "preferences" | "privacy" | "donate"
//   "open-file"        payload: string (path of a .json opened by double-click / drag; UI shows the import sheet)
