// Seed data for the in-browser mock backend (dev without Tauri, and unit tests).
import type { Asset } from "../bindings/Asset";
import type { CatalogCoin } from "../bindings/CatalogCoin";
import type { DefiAccount } from "../bindings/DefiAccount";
import type { DefiEvent } from "../bindings/DefiEvent";
import type { DefiSnapshot } from "../bindings/DefiSnapshot";
import type { Quote } from "../bindings/Quote";
import type { Settings } from "../bindings/Settings";
import type { Transaction } from "../bindings/Transaction";
import type { Wallet } from "../bindings/Wallet";

/** BRL per USD in the mock. */
export const FX_BRL = "5.5";

export interface MockDb {
  settings: Settings;
  wallets: Wallet[];
  assets: Asset[];
  transactions: Transaction[];
  quotes: Record<string, Quote>;
  lastQuoteAt: string | null;
  defiAccounts: DefiAccount[];
  defiEvents: DefiEvent[];
  snapshots: Record<string, DefiSnapshot>;
  dismissed: Record<string, boolean>;
  apiKeys: Record<string, boolean>;
  seq: number;
}

const iso = (daysAgo: number) => new Date(Date.now() - daysAgo * 86_400_000).toISOString();

function sparkline(base: number, drift: number, seed: number): string[] {
  const out: string[] = [];
  let v = base * (1 - drift / 100);
  for (let i = 0; i < 168; i++) {
    const noise = Math.sin(i * 0.37 + seed) * 0.006 + Math.cos(i * 0.11 + seed * 2) * 0.004;
    v = v * (1 + noise) + (base - v) * 0.02;
    out.push(v.toFixed(2));
  }
  out.push(String(base));
  return out;
}

function quote(
  coinId: string,
  symbol: string,
  usd: string,
  brl: string,
  ch: [string, string, string],
  cap: string,
): Quote {
  return {
    coinId,
    symbol,
    prices: { usd, brl },
    change1h: ch[0],
    change24h: ch[1],
    change7d: ch[2],
    marketCapUsd: cap,
    volume24hUsd: null,
    sparkline7d: sparkline(Number(usd), Number(ch[2]), symbol.length),
    image: null,
    fetchedAt: new Date(Date.now() - 4 * 60_000).toISOString(),
    source: "coingecko",
  };
}

export const CATALOG: CatalogCoin[] = [
  ["bitcoin", "btc", "Bitcoin"],
  ["ethereum", "eth", "Ethereum"],
  ["tether", "usdt", "Tether"],
  ["binancecoin", "bnb", "BNB"],
  ["solana", "sol", "Solana"],
  ["usd-coin", "usdc", "USDC"],
  ["ripple", "xrp", "XRP"],
  ["dogecoin", "doge", "Dogecoin"],
  ["cardano", "ada", "Cardano"],
  ["tron", "trx", "TRON"],
  ["chainlink", "link", "Chainlink"],
  ["avalanche-2", "avax", "Avalanche"],
  ["polkadot", "dot", "Polkadot"],
  ["polygon-ecosystem-token", "pol", "POL (ex-MATIC)"],
  ["dai", "dai", "Dai"],
  ["aave", "aave", "Aave"],
  ["uniswap", "uni", "Uniswap"],
  ["litecoin", "ltc", "Litecoin"],
  ["arbitrum", "arb", "Arbitrum"],
  ["optimism", "op", "Optimism"],
  ["wrapped-bitcoin", "wbtc", "Wrapped Bitcoin"],
  ["wrapped-steth", "wsteth", "Wrapped stETH"],
  ["brz", "brz", "BRZ"],
].map(([id, symbol, name], i) => ({ id, symbol, name, image: null, rank: i + 1 }));

export function seed(): MockDb {
  const settings: Settings = {
    baseCurrency: "BRL",
    provider: "coingecko",
    autoRefreshMinutes: 15,
    theme: "system",
    language: "pt-BR",
    displayUnits: ["BRL", "USD", "BTC", "ETH"],
    healthFactorAlert: "1.5",
    healthFactorNotify: true,
    rpcUrls: {},
    hideSmallBalances: false,
    smallBalanceThreshold: "1",
    privacyMode: false,
    notifications: true,
    appLock: false,
    appLockGraceMinutes: 1,
    // Dev aid: localStorage.mockFirstRun = "1" shows the first-run setup in the preview.
    onboarded: !(typeof localStorage !== "undefined" && localStorage.getItem("mockFirstRun")),
    checkUpdates: true,
    taxReport: null,
    taxSelfCustodyForeign: false,
  };

  const wallet = (id: string, name: string, color: string, order: number, icon: string | null): Wallet => ({
    id,
    name,
    color,
    icon,
    description: null,
    archived: false,
    excludeFromTotal: false,
    cashTargetPct: null,
    rebalanceBandPct: "3",
    cashAssetIds: [],
    order,
    createdAt: iso(300),
    btcMission: null,
    taxRegime: "unset",
  });
  const binance = {
    ...wallet("w-binance", "Binance", "#F0B90B", 0, "🟡"),
    cashTargetPct: "20",
    cashAssetIds: ["a-bn-usdt"],
  };
  const ledger = {
    ...wallet("w-ledger", "Ledger", "#F7931A", 1, "🔐"),
    btcMission: { target: "1", step: "0.1" },
  };
  const mb = { ...wallet("w-mb", "Mercado Bitcoin", "#00B37E", 2, "🇧🇷"), cashAssetIds: ["a-mb-brl"] };
  const old = { ...wallet("w-old", "Corretora antiga", "#888888", 3, null), archived: true };

  const asset = (
    id: string,
    walletId: string,
    coinId: string | null,
    symbol: string,
    name: string,
    kind: Asset["kind"] = "crypto",
  ): Asset => ({
    id,
    walletId,
    kind,
    coinId,
    symbol,
    name,
    image: null,
    manualPrice: null,
    manualPriceCurrency: null,
  });
  const assets: Asset[] = [
    asset("a-bn-btc", binance.id, "bitcoin", "BTC", "Bitcoin"),
    asset("a-bn-eth", binance.id, "ethereum", "ETH", "Ethereum"),
    asset("a-bn-usdt", binance.id, "tether", "USDT", "Tether"),
    asset("a-ld-btc", ledger.id, "bitcoin", "BTC", "Bitcoin"),
    asset("a-ld-eth", ledger.id, "ethereum", "ETH", "Ethereum"),
    asset("a-mb-sol", mb.id, "solana", "SOL", "Solana"),
    asset("a-mb-brl", mb.id, null, "BRL", "Real brasileiro", "fiat"),
    asset("a-old-ada", old.id, "cardano", "ADA", "Cardano"),
  ];

  let n = 0;
  const tx = (
    assetId: string,
    quantity: string,
    unitPrice: string | null,
    daysAgo: number,
    extra: Partial<Transaction> = {},
  ): Transaction => ({
    id: `t-${++n}`,
    assetId,
    type: "buy",
    quantity,
    unitPrice,
    priceSource: "user",
    priceCurrency: "BRL",
    fee: "0",
    feeCurrency: null,
    fundingSource: "own",
    borrowRoundId: null,
    transferId: null,
    swapId: null,
    origin: null,
    defiEventId: null,
    date: iso(daysAgo),
    note: null,
    ...extra,
  });
  const transactions: Transaction[] = [
    tx("a-bn-btc", "0.1", "300000", 200, { fee: "15", feeCurrency: "BRL" }),
    tx("a-bn-btc", "0.05", "350000", 90, { note: "Compra mensal" }),
    tx("a-bn-eth", "2", "15000", 120),
    tx("a-bn-usdt", "8000", "5.2", 100),
    tx("a-ld-btc", "0.15", "300000", 180),
    tx("a-ld-eth", "1", "12000", 150),
    tx("a-ld-eth", "0.5", "21000", 10, { priceSource: "market_estimate", fundingSource: "leverage" }),
    tx("a-mb-sol", "25", "800", 60),
    tx("a-mb-sol", "5", "1100", 20, { type: "sell" }),
    tx("a-mb-brl", "5000", "1", 30),
    tx("a-old-ada", "1000", "2", 400),
  ];

  const quotes: Record<string, Quote> = {
    bitcoin: quote("bitcoin", "btc", "80000", "440000", ["0.21", "2.35", "6.10"], "1590000000000"),
    ethereum: quote("ethereum", "eth", "4000", "22000", ["-0.12", "-1.80", "3.20"], "482000000000"),
    tether: quote("tether", "usdt", "1", "5.5", ["0.00", "0.01", "-0.02"], "160000000000"),
    solana: quote("solana", "sol", "180", "990", ["0.45", "4.75", "-2.10"], "86000000000"),
    "usd-coin": quote("usd-coin", "usdc", "1", "5.5", ["0.00", "0.00", "0.01"], "62000000000"),
    cardano: quote("cardano", "ada", "0.6", "3.3", ["0.10", "-0.50", "1.00"], "21000000000"),
    "wrapped-bitcoin": quote(
      "wrapped-bitcoin",
      "wbtc",
      "80000",
      "440000",
      ["0.21", "2.35", "6.10"],
      "12000000000",
    ),
  };

  const account: DefiAccount = {
    id: "d-aave",
    protocol: "aave-v3",
    address: "0x5e7a0c1d9b3f24e86a1c0d4b7f92e3a8c6b1d0f4",
    ens: null,
    label: "Aave principal",
    chains: ["ethereum"],
    displayUnits: ["BTC", "ETH", "USD"],
    lastSyncedBlock: { ethereum: 26564963 },
    lastSyncedAt: new Date(Date.now() - 12 * 60_000).toISOString(),
    historyStart: null,
    targetLeverage: "1.2",
    reserveUsd: "3000",
  };
  const ev = (
    id: string,
    type: DefiEvent["type"],
    asset: string,
    amount: string,
    usd: string,
    daysAgo: number,
    classification: DefiEvent["classification"],
    reviewed: boolean,
  ): DefiEvent => ({
    id,
    accountId: account.id,
    chain: "ethereum",
    market: "0x87870Bca3F3fD6335C3F4ce8392D69350B4fA4E2",
    txHash: `0x${id.replace(/\W/g, "").padEnd(64, "a")}`,
    logIndex: 0,
    type,
    asset,
    assetAddress: null,
    amount,
    valueUsdAtDate: usd,
    debtAsset: null,
    debtAmount: null,
    isDebt: false,
    date: iso(daysAgo),
    classification,
    reviewed,
    reason: null,
    note: null,
    borrowRoundId: null,
    destinationWalletId: null,
    sourceWalletId: null,
    sourceAmount: null,
    ignored: false,
  });
  const defiEvents: DefiEvent[] = [
    ev("e-1", "supply", "WBTC", "0.3", "18000", 80, "own_capital", true),
    { ...ev("e-2", "borrow", "USDC", "6000", "6000", 79, "leverage", true), reason: "recompra_colateral" },
    ev("e-3", "supply", "WBTC", "0.1", "6000", 79, "leverage", false),
  ];
  const snapshot: DefiSnapshot = {
    accountId: account.id,
    supplies: [
      {
        chain: "ethereum",
        market: "0x87870Bca3F3fD6335C3F4ce8392D69350B4fA4E2",
        marketName: "AaveV3Ethereum",
        asset: "WBTC",
        assetAddress: "0x2260FAC5E5542a773Aa44fBCfeDf7C193bc2C599",
        assetName: "Wrapped BTC",
        image: null,
        amount: "0.4",
        usd: "32000",
        usdPerToken: "80000",
        apy: "0.0001",
        isCollateral: true,
      },
    ],
    borrows: [
      {
        chain: "ethereum",
        market: "0x87870Bca3F3fD6335C3F4ce8392D69350B4fA4E2",
        marketName: "AaveV3Ethereum",
        asset: "USDC",
        assetAddress: "0xA0b86991c6218b36c1d19D4a2e9Eb0cE3606eB48",
        assetName: "USD Coin",
        image: null,
        amount: "6300",
        usd: "6300",
        usdPerToken: "1",
        apy: "0.0418",
        isCollateral: false,
      },
    ],
    markets: [
      {
        chain: "ethereum",
        market: "0x87870Bca3F3fD6335C3F4ce8392D69350B4fA4E2",
        marketName: "AaveV3Ethereum",
        healthFactor: "3.9619",
        totalCollateralUsd: "32000",
        totalDebtUsd: "6300",
        netWorthUsd: "25700",
        ltv: "0.73",
        liquidationThreshold: "0.78",
        netApy: "-0.0101",
      },
    ],
    blocks: { ethereum: 26564963 },
    fetchedAt: account.lastSyncedAt!,
    source: "api",
  };

  return {
    settings,
    wallets: [binance, ledger, mb, old],
    assets,
    transactions,
    quotes,
    lastQuoteAt: new Date(Date.now() - 4 * 60_000).toISOString(),
    defiAccounts: [account],
    defiEvents,
    snapshots: { [account.id]: snapshot },
    dismissed: {},
    apiKeys: {},
    seq: 1000,
  };
}
