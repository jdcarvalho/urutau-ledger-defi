// In-memory implementation of every command in ../api.ts, used outside Tauri.
// Arithmetic uses the exact string decimal helpers (no floats).
import type { TaxHolding } from "../bindings/TaxHolding";
import type { TaxIssue } from "../bindings/TaxIssue";
import type { TaxReportBr } from "../bindings/TaxReportBr";
import type { DatabaseInfo } from "../bindings/DatabaseInfo";
import type { AllocationSlice } from "../bindings/AllocationSlice";
import type { AppState } from "../bindings/AppState";
import type { Asset } from "../bindings/Asset";
import type { AssetInput } from "../bindings/AssetInput";
import type { DatabaseStatus } from "../bindings/DatabaseStatus";
import type { DatabaseUnlock } from "../bindings/DatabaseUnlock";
import type { BackupInfo } from "../bindings/BackupInfo";
import type { CmcChoice } from "../bindings/CmcChoice";
import type { CmcImportResult } from "../bindings/CmcImportResult";
import type { CmcPreview } from "../bindings/CmcPreview";
import type { BuySimulation } from "../bindings/BuySimulation";
import type { CapitalReport } from "../bindings/CapitalReport";
import type { CashStatus } from "../bindings/CashStatus";
import type { Candle } from "../bindings/Candle";
import type { CandleInterval } from "../bindings/CandleInterval";
import type { CandleSeries } from "../bindings/CandleSeries";
import type { ChartDrawing } from "../bindings/ChartDrawing";
import type { ClassifyInput } from "../bindings/ClassifyInput";
import type { DefiAccount } from "../bindings/DefiAccount";
import type { DefiAccountInput } from "../bindings/DefiAccountInput";
import type { DefiLeveragePlanInput } from "../bindings/DefiLeveragePlanInput";
import type { DefiProbe } from "../bindings/DefiProbe";
import type { DefiEvent } from "../bindings/DefiEvent";
import type { DefiPositionView } from "../bindings/DefiPositionView";
import type { ImportMode } from "../bindings/ImportMode";
import type { ImportPreview } from "../bindings/ImportPreview";
import type { ImportResult } from "../bindings/ImportResult";
import type { MissionProgress } from "../bindings/MissionProgress";
import type { PortfolioView } from "../bindings/PortfolioView";
import type { PositionRow } from "../bindings/PositionRow";
import type { PositionStats } from "../bindings/PositionStats";
import type { PriceQuery } from "../bindings/PriceQuery";
import type { ProjectWithdrawInput } from "../bindings/ProjectWithdrawInput";
import type { ProjectWithdrawResult } from "../bindings/ProjectWithdrawResult";
import type { RebalanceSuggestion } from "../bindings/RebalanceSuggestion";
import type { RebalanceView } from "../bindings/RebalanceView";
import type { ReconciliationLine } from "../bindings/ReconciliationLine";
import type { RefreshResult } from "../bindings/RefreshResult";
import type { Settings } from "../bindings/Settings";
import type { SimulateBuyInput } from "../bindings/SimulateBuyInput";
import type { SwapInput } from "../bindings/SwapInput";
import type { SyncResult } from "../bindings/SyncResult";
import type { Transaction } from "../bindings/Transaction";
import type { TransactionInput } from "../bindings/TransactionInput";
import type { TransferInput } from "../bindings/TransferInput";
import type { UnitResult } from "../bindings/UnitResult";
import type { Wallet } from "../bindings/Wallet";
import type { WalletInput } from "../bindings/WalletInput";
import { emitLocal } from "../events";
import * as D from "../lib/decimal";
import { CATALOG, FX_BRL, seed, type MockDb } from "./data";

const MOCK_DB = "/mock/Library/Application Support/portfolio/portfolio.db";
const freshDbInfo = (): DatabaseInfo => ({
  path: MOCK_DB,
  defaultPath: MOCK_DB,
  isDefault: true,
  missingPath: null,
  encrypted: false,
  password: false,
  plainBackups: 1,
});
let dbInfo = freshDbInfo();
export const MOCK_DB_KEY = "URUTAU-DB-K7QM-4XRT-9BWD-2HNE-6YCP-3FA8-GMZ1";
/** A backup made with this key asks for it. */
export const MOCK_OLD_DB_KEY = "URUTAU-DB-0000-1111-2222-3333-4444-5555-6666";
/**
 * Database closed at startup (tests). In the browser preview, localStorage.mockDatabase =
 * "password" or "vault" starts with it closed; the password is "senha-mock".
 */
let closedDb: DatabaseUnlock | null = null;
let mockPassword = "senha-mock";
export function closeMockDatabase(unlock: DatabaseUnlock): void {
  closedDb = unlock;
}
const dbStatus = (): DatabaseStatus => ({ open: !closedDb, path: dbInfo.path, unlock: closedDb });
if (typeof localStorage !== "undefined") {
  const v = localStorage.getItem("mockDatabase");
  if (v === "password" || v === "vault") closedDb = v;
}
let db: MockDb = seed();

/** Resets the mock database (tests). */
let drawings: ChartDrawing[] = [];
let indicators: Record<string, unknown> = {};

export function resetMock(): void {
  drawings = [];
  indicators = {};
  db = seed();
  dbInfo = freshDbInfo();
  closedDb = null;
  mockPassword = "senha-mock";
  urutauSync = syncOff();
}

const FIAT_PER_USD: Record<string, string> = { USD: "1", BRL: FX_BRL, EUR: "0.92" };
const STABLE = new Set(["USDT", "USDC", "DAI", "BRZ", "FDUSD"]);
const USD_PRICE: Record<string, string> = {
  BTC: "80000",
  WBTC: "80000",
  ETH: "4000",
  WETH: "4000",
  USD: "1",
  USDC: "1",
};

function fail(code: string, field: string | null = null): never {
  throw { code, message: code, field };
}

const nextId = (p: string) => `${p}-${++db.seq}`;
const clone = <T>(v: T): T => JSON.parse(JSON.stringify(v)) as T;
const pct = (part: string, total: string) => (D.sign(total) === 0 ? null : D.mul(D.div(part, total)!, "100"));

function fx(from: string, to: string): string | null {
  const f = FIAT_PER_USD[from.toUpperCase()];
  const t = FIAT_PER_USD[to.toUpperCase()];
  if (!f || !t) return null;
  return D.div(t, f);
}

function assetPrice(a: Asset, currency: string): string | null {
  if (a.kind === "fiat") return fx(a.symbol, currency);
  if (a.kind === "manual") {
    if (!a.manualPrice) return null;
    const r = fx(a.manualPriceCurrency ?? currency, currency);
    return r ? D.mul(a.manualPrice, r) : null;
  }
  const q = a.coinId ? db.quotes[a.coinId] : undefined;
  if (!q) return null;
  const direct = q.prices[currency.toLowerCase()];
  if (direct) return direct;
  const usd = q.prices.usd;
  const r = fx("USD", currency);
  return usd && r ? D.mul(usd, r) : null;
}

function position(assetId: string): PositionStats {
  const asset = db.assets.find((a) => a.id === assetId);
  const base = db.settings.baseCurrency;
  const txs = db.transactions
    .filter((t) => t.assetId === assetId)
    .sort((a, b) => a.date.localeCompare(b.date));
  let qty = "0";
  let cost = "0";
  let realized = "0";
  let own = "0";
  let lev = "0";
  let est = false;
  let oversold = false;
  const txPnl: PositionStats["txPnl"] = [];
  for (const t of txs) {
    const rate = fx(t.priceCurrency, base) ?? "1";
    const price = t.unitPrice ? D.mul(t.unitPrice, rate) : null;
    const fee = D.mul(t.fee, rate);
    if (t.priceSource === "market_estimate") est = true;
    const inbound =
      t.type === "buy" || t.type === "transfer_in" || (t.type === "adjustment" && D.sign(t.quantity) > 0);
    if (inbound) {
      cost = D.add(cost, D.add(D.mul(t.quantity, price ?? "0"), fee));
      txPnl.push({ txId: t.id, cost: price ? D.add(D.mul(t.quantity, price), fee) : null, realized: null });
      qty = D.add(qty, t.quantity);
      if (t.fundingSource === "own") own = D.add(own, t.quantity);
      else lev = D.add(lev, t.quantity);
    } else {
      let out = D.abs(t.quantity);
      if (D.cmp(out, qty) > 0) {
        oversold = true;
        out = qty;
      }
      const avg = D.sign(qty) === 0 ? "0" : D.div(cost, qty)!;
      const r = t.type === "sell" && price ? D.sub(D.mul(out, D.sub(price, avg)), fee) : null;
      if (r) realized = D.add(realized, r);
      txPnl.push({ txId: t.id, cost: r ? D.mul(out, avg) : null, realized: r });
      const before = qty;
      qty = D.sub(qty, out);
      cost = D.sign(qty) === 0 ? "0" : D.mul(qty, avg);
      if (D.sign(before) !== 0) {
        const keep = D.div(qty, before)!;
        own = D.mul(own, keep);
        lev = D.mul(lev, keep);
      }
    }
  }
  return {
    quantity: qty,
    avgCost: D.sign(qty) === 0 ? "0" : D.div(cost, qty)!,
    totalCost: cost,
    realizedPnl: realized,
    costCurrency: asset ? base : base,
    ownQuantity: own,
    leverageQuantity: lev,
    hasEstimates: est,
    incomplete: false,
    oversold,
    txPnl,
  };
}

function buildRows(walletId: string | null): PositionRow[] {
  const base = db.settings.baseCurrency;
  const scope = db.wallets.filter((w) => (walletId ? w.id === walletId : !w.archived && !w.excludeFromTotal));
  const ids = new Set(scope.map((w) => w.id));
  const groups = new Map<string, Asset[]>();
  for (const a of db.assets.filter((x) => ids.has(x.walletId))) {
    const key = walletId ? a.id : a.coinId ? `coin:${a.coinId}` : `sym:${a.symbol}:${a.kind}`;
    groups.set(key, [...(groups.get(key) ?? []), a]);
  }
  const rows: PositionRow[] = [];
  for (const [key, members] of groups) {
    const first = members[0];
    const stats = members.map((m) => position(m.id));
    const quantity = D.sum(stats.map((s) => s.quantity));
    const totalCost = D.sum(stats.map((s) => s.totalCost));
    const realized = D.sum(stats.map((s) => s.realizedPnl));
    const price = assetPrice(first, base);
    const q = first.coinId ? db.quotes[first.coinId] : undefined;
    const value = price ? D.mul(price, quantity) : null;
    const unrealized = value ? D.sub(value, totalCost) : null;
    rows.push({
      key,
      assetIds: members.map((m) => m.id),
      walletIds: members.map((m) => m.walletId),
      coinId: first.coinId,
      symbol: first.symbol,
      name: first.name,
      image: first.image,
      kind: first.kind,
      source: "wallet",
      isDebt: false,
      isCash: members.some((m) => scope.find((w) => w.id === m.walletId)?.cashAssetIds.includes(m.id)),
      price,
      change1h: q?.change1h ?? null,
      change24h: q?.change24h ?? null,
      change7d: q?.change7d ?? null,
      marketCap: q?.marketCapUsd ?? null,
      sparkline7d: q?.sparkline7d ?? [],
      quantity,
      value,
      pct: null,
      avgCost: D.sign(quantity) === 0 ? "0" : D.div(totalCost, quantity)!,
      totalCost,
      realizedPnl: realized,
      unrealizedPnl: unrealized,
      pnlPct: unrealized && D.sign(totalCost) !== 0 ? pct(unrealized, totalCost) : null,
      hasEstimates: stats.some((s) => s.hasEstimates),
      incomplete: false,
      priceStale: q ? Date.now() - new Date(q.fetchedAt).getTime() > 30 * 60_000 : false,
      priceFetchedAt: q?.fetchedAt ?? null,
    });
  }
  if (!walletId) {
    const rate = fx("USD", base)!;
    for (const acc of db.defiAccounts) {
      const snap = db.snapshots[acc.id];
      if (!snap) continue;
      for (const [list, isDebt] of [
        [snap.supplies, false],
        [snap.borrows, true],
      ] as const) {
        for (const r of list) {
          const v = D.mul(r.usd, rate);
          const coin = r.asset === "WBTC" ? "wrapped-bitcoin" : r.asset === "USDC" ? "usd-coin" : null;
          const q = coin ? db.quotes[coin] : undefined;
          rows.push({
            key: `aave:${acc.id}:${r.chain}:${r.asset}:${isDebt ? "debt" : "supply"}`,
            assetIds: [],
            walletIds: [],
            coinId: coin,
            symbol: r.asset,
            name: r.assetName,
            image: r.image,
            kind: "crypto",
            source: "aave",
            isDebt,
            isCash: false,
            price: D.mul(r.usdPerToken, rate),
            change1h: q?.change1h ?? null,
            change24h: q?.change24h ?? null,
            change7d: q?.change7d ?? null,
            marketCap: q?.marketCapUsd ?? null,
            sparkline7d: q?.sparkline7d ?? [],
            quantity: isDebt ? D.neg(r.amount) : r.amount,
            value: isDebt ? D.neg(v) : v,
            pct: null,
            avgCost: "0",
            totalCost: "0",
            realizedPnl: "0",
            unrealizedPnl: null,
            pnlPct: null,
            hasEstimates: false,
            incomplete: false,
            priceStale: false,
            priceFetchedAt: null,
          });
        }
      }
    }
  }
  const total = D.sum(rows.map((r) => r.value));
  for (const r of rows) r.pct = r.value ? pct(r.value, total) : null;
  rows.sort((a, b) => D.cmp(b.value ?? "0", a.value ?? "0"));
  return rows;
}

function allocation(rows: PositionRow[]): AllocationSlice[] {
  const by = new Map<string, string>();
  for (const r of rows) {
    if (r.isDebt || !r.value || D.sign(r.value) <= 0) continue;
    const k = r.symbol.toUpperCase();
    by.set(k, D.add(by.get(k) ?? "0", r.value));
  }
  const gross = D.sum([...by.values()]);
  if (D.sign(gross) === 0) return [];
  const slices: AllocationSlice[] = [];
  let others = "0";
  for (const [label, value] of by) {
    const p = pct(value, gross)!;
    if (D.cmp(p, "2") < 0) others = D.add(others, value);
    else slices.push({ label, value, pct: p, isOthers: false });
  }
  slices.sort((a, b) => D.cmp(b.value, a.value));
  if (D.sign(others) > 0)
    slices.push({ label: "others", value: others, pct: pct(others, gross)!, isOthers: true });
  return slices;
}

const BTC_LIKE = ["bitcoin", "wrapped-bitcoin", "coinbase-wrapped-btc", "tbtc"];

/** Same rules as `mission_progress` in crates/core/src/portfolio.rs. */
function missionProgress(walletId: string | null, rows: PositionRow[]): MissionProgress | null {
  const mission = walletId ? db.wallets.find((w) => w.id === walletId)?.btcMission : null;
  if (!mission) return null;
  const held = rows
    .filter((r) => !r.isDebt && r.source === "wallet" && r.coinId && BTC_LIKE.includes(r.coinId))
    .reduce((acc, r) => D.add(acc, r.quantity), "0");
  const milestones: string[] = [];
  for (
    let m = mission.step;
    D.cmp(m, mission.target) < 0 && milestones.length < 100;
    m = D.add(m, mission.step)
  )
    milestones.push(m);
  milestones.push(mission.target);
  const reached = milestones.filter((m) => D.cmp(held, m) >= 0).length;
  const next = milestones.find((m) => D.cmp(held, m) < 0) ?? null;
  const raw = D.mul(D.div(held, mission.target)!, "100");
  return {
    target: mission.target,
    step: mission.step,
    held,
    pct: D.cmp(raw, "100") > 0 ? "100" : raw,
    milestones,
    reached,
    nextMilestone: next,
    toNext: next ? D.sub(next, held) : "0",
    remaining: D.cmp(held, mission.target) >= 0 ? "0" : D.sub(mission.target, held),
    done: D.cmp(held, mission.target) >= 0,
  };
}

function view(walletId: string | null): PortfolioView {
  const base = db.settings.baseCurrency;
  const rows = buildRows(walletId);
  const total = D.sum(rows.map((r) => r.value));
  let change = "0";
  let prev = "0";
  for (const r of rows) {
    if (!r.value) continue;
    const p = r.change24h ? D.div(r.value, D.add("1", D.div(r.change24h, "100")!))! : r.value;
    change = D.add(change, D.sub(r.value, p));
    prev = D.add(prev, p);
  }
  const unitPrice = (u: string): string | null => {
    const r = fx(base, u);
    if (r) return D.mul(total, r);
    const coin = CATALOG.find((c) => c.symbol.toUpperCase() === u.toUpperCase());
    const p = coin ? db.quotes[coin.id]?.prices[base.toLowerCase()] : undefined;
    return p ? D.round(D.div(total, p)!, 8) : null;
  };
  return {
    rows,
    btcMission: missionProgress(walletId, rows),
    allocation: allocation(rows),
    summary: {
      currency: base,
      total,
      change24hValue: change,
      change24hPct: D.sign(prev) === 0 ? null : pct(change, prev),
      pnlTotal: D.sum(rows.map((r) => D.add(r.realizedPnl, r.unrealizedPnl ?? "0"))),
      costTotal: D.sum(rows.map((r) => r.totalCost)),
      units: db.settings.displayUnits.map((u) => ({ unit: u, value: unitPrice(u) })),
      unpriced: rows.filter((r) => !r.price && D.sign(r.quantity) !== 0).map((r) => r.symbol),
      oldestQuoteAt: db.lastQuoteAt,
    },
  };
}

function walletHoldings(walletId: string) {
  const w = db.wallets.find((x) => x.id === walletId) ?? fail("not_found");
  return db.assets
    .filter((a) => a.walletId === walletId)
    .map((a) => {
      const s = position(a.id);
      return {
        asset: a,
        stats: s,
        price: assetPrice(a, db.settings.baseCurrency) ?? "0",
        isCash: w.cashAssetIds.includes(a.id),
      };
    });
}

function rebalance(walletId: string): RebalanceView {
  const w = db.wallets.find((x) => x.id === walletId) ?? fail("not_found");
  if (!w.cashTargetPct) return { walletId, status: null, suggestion: null, dismissed: false };
  const hs = walletHoldings(walletId);
  const total = D.sum(hs.map((h) => D.mul(h.stats.quantity, h.price)));
  const cash = D.sum(hs.filter((h) => h.isCash).map((h) => D.mul(h.stats.quantity, h.price)));
  const cashPct = pct(cash, total) ?? "0";
  const target = w.cashTargetPct;
  const band = w.rebalanceBandPct;
  const inBand =
    D.sign(total) === 0 ||
    (D.cmp(cashPct, D.sub(target, band)) >= 0 && D.cmp(cashPct, D.add(target, band)) <= 0);
  const status: CashStatus = {
    cashValue: cash,
    totalValue: total,
    cashPct,
    targetPct: target,
    bandPct: band,
    inBand,
    adjustment: D.sub(cash, D.mul(D.div(target, "100")!, total)),
  };
  let suggestion: RebalanceSuggestion | null = null;
  if (!inBand) {
    const action = D.sign(status.adjustment) > 0 ? "buy" : "sell";
    const amount = D.abs(status.adjustment);
    const risk = hs.filter((h) => !h.isCash && D.sign(D.mul(h.stats.quantity, h.price)) > 0);
    const riskTotal = D.sum(risk.map((h) => D.mul(h.stats.quantity, h.price)));
    suggestion = {
      status,
      action,
      amount,
      legs: risk.map((h) => {
        const value = D.div(D.mul(amount, D.mul(h.stats.quantity, h.price)), riskTotal)!;
        const quantity = D.round(D.div(value, h.price)!, 8);
        const newAvg =
          action === "buy"
            ? D.div(
                D.add(D.mul(h.stats.quantity, h.stats.avgCost), D.mul(quantity, h.price)),
                D.add(h.stats.quantity, quantity),
              )
            : null;
        return {
          assetId: h.asset.id,
          symbol: h.asset.symbol,
          value,
          quantity,
          price: h.price,
          newAvgCost: newAvg,
        };
      }),
    };
  }
  return { walletId, status, suggestion, dismissed: !!db.dismissed[walletId] };
}

function newTx(
  input: Partial<Transaction> & { assetId: string; type: Transaction["type"]; quantity: string },
): Transaction {
  return {
    id: nextId("t"),
    unitPrice: null,
    priceSource: "user",
    priceCurrency: db.settings.baseCurrency,
    fee: "0",
    feeCurrency: null,
    fundingSource: "own",
    borrowRoundId: null,
    transferId: null,
    swapId: null,
    origin: null,
    defiEventId: null,
    date: new Date().toISOString(),
    note: null,
    ...input,
  };
}

function capitalReport(acc: DefiAccount): CapitalReport {
  const evs = db.defiEvents
    .filter((e) => e.accountId === acc.id && !e.ignored)
    .sort((a, b) => a.date.localeCompare(b.date));
  let a = "0";
  let r = "0";
  let entry = "0";
  let withdrawnUsd = "0";
  const splits: CapitalReport["splits"] = [];
  for (const e of evs) {
    if (e.type === "supply" && e.classification === "own_capital") {
      a = D.add(a, e.amount);
      entry = D.add(entry, e.valueUsdAtDate ?? "0");
    } else if (
      (e.type === "withdraw" && e.classification === "withdrawal") ||
      (e.type === "borrow" && e.classification === "expense")
    ) {
      const usd = e.valueUsdAtDate ?? "0";
      withdrawnUsd = D.add(withdrawnUsd, usd);
      const btc = e.asset.includes("BTC") ? e.amount : D.div(usd, USD_PRICE.BTC)!;
      const room = D.max("0", D.sub(a, r));
      const recovered = D.min(btc, room);
      r = D.add(r, btc);
      if (e.type === "withdraw")
        splits.push({
          eventId: e.id,
          asset: e.asset,
          recoveredAmount: recovered,
          profitAmount: D.sub(btc, recovered),
        });
    }
  }
  const snap = db.snapshots[acc.id];
  const coll = snap ? D.sum(snap.supplies.map((s) => s.usd)) : "0";
  const debt = snap ? D.sum(snap.borrows.map((s) => s.usd)) : "0";
  const pl = D.sub(coll, debt);
  const units: UnitResult[] = acc.displayUnits
    .filter((u) => USD_PRICE[u.toUpperCase()])
    .map((u) => {
      const p = USD_PRICE[u.toUpperCase()];
      const conv = (btc: string) => D.div(D.mul(btc, USD_PRICE.BTC), p)!;
      const A = conv(a);
      const R = conv(r);
      const PL = D.div(pl, p)!;
      const risk = D.max("0", D.sub(A, R));
      const total = D.sub(D.add(PL, R), A);
      return {
        unit: u,
        contributed: A,
        withdrawn: R,
        netWorth: PL,
        capitalAtRisk: risk,
        realizedProfit: D.max("0", D.sub(R, A)),
        unrealizedProfit: D.sub(PL, risk),
        totalResult: total,
        returnPct: D.sign(A) === 0 ? null : pct(total, A),
      };
    });
  return {
    basket: D.sign(a) === 0 ? [] : [{ symbol: "BTC", contributed: a, withdrawn: r }],
    units,
    entryCostUsd: entry,
    withdrawnUsd,
    netWorthUsd: pl,
    resultUsd: D.sub(D.add(pl, withdrawnUsd), entry),
    recoveredPct: D.sign(a) === 0 ? "0" : D.min("100", pct(r, a)!),
    splits,
    noOwnCapital: D.sign(a) === 0,
    approximate: false,
    missingPrices: [],
  };
}

function reconciliation(acc: DefiAccount): ReconciliationLine[] {
  const snap = db.snapshots[acc.id];
  if (!snap) return [];
  const evs = db.defiEvents.filter((e) => e.accountId === acc.id && !e.ignored);
  const computed = (asset: string, debt: boolean) =>
    D.sum(
      evs.map((e) => {
        if (e.asset !== asset) return "0";
        if (e.type === "adjustment") return e.isDebt === debt ? e.amount : "0";
        if (!debt && e.type === "supply") return e.amount;
        if (!debt && e.type === "withdraw") return D.neg(e.amount);
        if (debt && e.type === "borrow") return e.amount;
        if (debt && e.type === "repay") return D.neg(e.amount);
        return "0";
      }),
    );
  const lines = (list: typeof snap.supplies, debt: boolean) =>
    list.map((p) => {
      const c = computed(p.asset, debt);
      const diff = D.sub(p.amount, c);
      return {
        chain: p.chain,
        asset: p.asset,
        isDebt: debt,
        computed: c,
        onChain: p.amount,
        difference: diff,
        isInterest: (D.sign(c) > 0 && D.sign(diff) >= 0) || D.sign(diff) === 0,
      };
    });
  return [...lines(snap.supplies, false), ...lines(snap.borrows, true)];
}

function defiView(id: string): DefiPositionView {
  const acc = db.defiAccounts.find((a) => a.id === id) ?? fail("not_found");
  const snap = db.snapshots[id] ?? null;
  const hf = snap
    ? ((snap.markets.map((m) => m.healthFactor).filter(Boolean) as string[]).sort(D.cmp)[0] ?? null)
    : null;
  return {
    account: acc,
    snapshot: snap,
    report: capitalReport(acc),
    events: db.defiEvents.filter((e) => e.accountId === id).sort((a, b) => b.date.localeCompare(a.date)),
    rounds: [],
    reconciliation: reconciliation(acc),
    minHealthFactor: hf,
    healthFactorAlert: hf ? D.cmp(hf, db.settings.healthFactorAlert) < 0 : false,
  };
}

const CANDLE_MS: Partial<Record<CandleInterval, number>> = {
  "15m": 900_000,
  "1h": 3_600_000,
  "4h": 14_400_000,
  "12h": 43_200_000,
  "1d": 86_400_000,
  "1w": 604_800_000,
  "1M": 2_592_000_000,
};

function candlesFor(
  coinId: string,
  interval: CandleInterval,
  before: string | null,
  inBase: boolean,
): CandleSeries {
  const currency = inBase ? db.settings.baseCurrency : "USD";
  const price = Number(db.quotes[coinId]?.prices[currency.toLowerCase()] ?? "100");
  const step = CANDLE_MS[interval] ?? 86_400_000;
  // Months since 1970, or steps of the interval.
  const monthly = interval === "1M";
  const index = (ms: number) => {
    const d = new Date(ms);
    return monthly ? (d.getUTCFullYear() - 1970) * 12 + d.getUTCMonth() : Math.floor(ms / step);
  };
  const end = index(before ? new Date(before).getTime() - 1 : Date.now());
  const now = index(Date.now());
  // A function of time, so the pages line up; it ends at the current price.
  const wave = (i: number) =>
    Math.sin(i * 0.21) * 0.05 + Math.sin(i * 0.037) * 0.12 + Math.sin(i * 1.7) * 0.01;
  const at = (i: number) => price * (1 + wave(i) - wave(now));
  const n = 300;
  const candles: Candle[] = [];
  for (let i = end - n + 1; i <= end; i++) {
    const [o, c] = [at(i - 1), at(i)];
    const wick = price * 0.008 * (1 + Math.abs(Math.sin(i * 2.3)));
    candles.push({
      t: new Date(monthly ? Date.UTC(1970, i) : i * step).toISOString(),
      open: o.toPrecision(8),
      high: (Math.max(o, c) + wick).toPrecision(8),
      low: (Math.min(o, c) - wick).toPrecision(8),
      close: c.toPrecision(8),
      volume: (1000 * (1.2 + Math.sin(i))).toFixed(2),
    });
  }
  return {
    candles,
    interval,
    intervals: Object.keys(CANDLE_MS) as CandleInterval[],
    currency,
    rate: inBase ? (FIAT_PER_USD[currency] ?? "1") : "1",
    source: "binance",
    hasMore: now - end < 1200,
  };
}

let lastRefresh = 0;

type Args = Record<string, unknown>;
type Handler = (args: Args) => unknown;

const handlers: Record<string, Handler> = {
  get_state: (): AppState => ({
    settings: db.settings,
    wallets: [...db.wallets].sort((a, b) => a.order - b.order),
    assets: db.assets,
    defiAccounts: db.defiAccounts,
    lastQuoteAt: db.lastQuoteAt,
    catalogSize: CATALOG.length,
    newDeposits: db.defiEvents.filter(
      (e) => !e.reviewed && !e.ignored && (e.type === "supply" || e.type === "borrow"),
    ).length,
    appVersion: "1.1.1-mock",
    appCommit: "mock",
    appBuildDate: new Date().toISOString(),
  }),
  get_portfolio_view: ({ walletId }) => view((walletId as string | null) ?? null),

  create_wallet: ({ input }) => {
    const i = input as WalletInput;
    if (!i.name.trim()) fail("wallet.name_required", "name");
    const w: Wallet = {
      id: nextId("w"),
      name: i.name.trim(),
      color: i.color,
      icon: i.icon,
      description: i.description,
      archived: false,
      excludeFromTotal: false,
      cashTargetPct: null,
      rebalanceBandPct: "3",
      cashAssetIds: [],
      order: db.wallets.length,
      createdAt: new Date().toISOString(),
      taxRegime: "unset",
      btcMission: null,
    };
    db.wallets.push(w);
    return w;
  },
  update_wallet: ({ wallet }) => {
    const w = wallet as Wallet;
    if (!w.name.trim()) fail("wallet.name_required", "name");
    if (w.cashTargetPct && (D.cmp(w.cashTargetPct, "0") < 0 || D.cmp(w.cashTargetPct, "100") > 0))
      fail("wallet.cash_target_range", "cashTargetPct");
    const i = db.wallets.findIndex((x) => x.id === w.id);
    if (i < 0) fail("not_found");
    db.wallets[i] = w;
    delete db.dismissed[w.id];
    return w;
  },
  delete_wallet: ({ id }) => {
    const ids = new Set(db.assets.filter((a) => a.walletId === id).map((a) => a.id));
    db.transactions = db.transactions.filter((t) => !ids.has(t.assetId));
    db.assets = db.assets.filter((a) => a.walletId !== id);
    db.wallets = db.wallets.filter((w) => w.id !== id);
  },
  reorder_wallets: ({ ids }) => {
    (ids as string[]).forEach((id, i) => {
      const w = db.wallets.find((x) => x.id === id);
      if (w) w.order = i;
    });
  },

  add_asset: ({ input }) => {
    const i = input as AssetInput;
    if (!i.symbol.trim()) fail("asset.symbol_required", "symbol");
    if (i.kind === "crypto" && !i.coinId) fail("asset.coin_id_required", "coinId");
    const a: Asset = { id: nextId("a"), ...i, symbol: i.symbol.toUpperCase() };
    db.assets.push(a);
    const w = db.wallets.find((x) => x.id === i.walletId);
    if (w && (a.kind === "fiat" || STABLE.has(a.symbol))) w.cashAssetIds.push(a.id);
    if (a.coinId && !db.quotes[a.coinId]) {
      const c = CATALOG.find((x) => x.id === a.coinId);
      db.quotes[a.coinId] = {
        coinId: a.coinId,
        symbol: c?.symbol ?? a.symbol.toLowerCase(),
        prices: { usd: "10", brl: "55" },
        change1h: "0.1",
        change24h: "1.2",
        change7d: "-3.4",
        marketCapUsd: null,
        volume24hUsd: null,
        sparkline7d: [],
        image: null,
        fetchedAt: new Date().toISOString(),
        source: "coingecko",
      };
    }
    return a;
  },
  update_asset: ({ asset }) => {
    const a = asset as Asset;
    const i = db.assets.findIndex((x) => x.id === a.id);
    if (i < 0) fail("not_found");
    db.assets[i] = a;
    return a;
  },
  delete_asset: ({ id }) => {
    db.assets = db.assets.filter((a) => a.id !== id);
    db.transactions = db.transactions.filter((t) => t.assetId !== id);
  },
  list_transactions: ({ assetIds }) =>
    db.transactions
      .filter((t) => (assetIds as string[]).includes(t.assetId))
      .sort((a, b) => b.date.localeCompare(a.date)),
  save_transaction: ({ input }) => {
    const i = input as TransactionInput;
    if (i.type === "adjustment" ? D.sign(i.quantity) === 0 : D.sign(i.quantity) <= 0)
      fail("tx.quantity_positive", "quantity");
    if (D.sign(i.fee) < 0) fail("tx.negative_fee", "fee");
    if (new Date(i.date).getTime() > Date.now() + 86_400_000) fail("tx.future_date", "date");
    const asset = db.assets.find((a) => a.id === i.assetId) ?? fail("not_found");
    if (i.id && db.transactions.find((t) => t.id === i.id)?.swapId) fail("tx.swap_not_editable");
    let unitPrice = i.unitPrice;
    let priceSource: Transaction["priceSource"] = "user";
    if (!unitPrice && i.totalPaid) unitPrice = D.div(i.totalPaid, i.quantity);
    if (!unitPrice && (i.type === "buy" || i.type === "sell")) {
      unitPrice = assetPrice(asset, i.priceCurrency) ?? fail("tx.no_market_price", "unitPrice");
      priceSource = "market_estimate";
    }
    if (i.type === "sell" && D.cmp(i.quantity, position(asset.id).quantity) > 0 && !i.id)
      fail("tx.insufficient_quantity", "quantity");
    const tx: Transaction = newTx({
      ...i,
      id: i.id ?? nextId("t"),
      unitPrice,
      priceSource,
      origin: "manual",
    });
    const idx = db.transactions.findIndex((t) => t.id === tx.id);
    if (idx >= 0) db.transactions[idx] = tx;
    else db.transactions.push(tx);
    return tx;
  },
  delete_transaction: ({ id }) => {
    const t = db.transactions.find((x) => x.id === id);
    const linked = (x: Transaction) =>
      x.id === id ||
      (!!t?.transferId && x.transferId === t.transferId) ||
      (!!t?.swapId && x.swapId === t.swapId);
    db.transactions = db.transactions.filter((x) => !linked(x));
  },
  swap: ({ input }) => {
    const i = input as SwapInput;
    const from = db.assets.find((a) => a.id === i.fromAssetId) ?? fail("not_found");
    const to = db.assets.find((a) => a.id === i.toAssetId) ?? fail("not_found");
    if (from.id === to.id) fail("tx.swap_same_asset");
    if (D.sign(i.fromQuantity) <= 0) fail("tx.quantity_positive", "quantity");
    if (D.sign(i.toQuantity) <= 0) fail("tx.quantity_positive", "toQuantity");
    if (D.sign(i.unitPrice) <= 0) fail("tx.swap_price_positive", "unitPrice");
    if (D.cmp(i.fromQuantity, position(from.id).quantity) > 0) fail("tx.insufficient_quantity", "quantity");
    const swapId = nextId("s");
    const common = {
      priceCurrency: i.priceCurrency.toUpperCase(),
      swapId,
      origin: "swap" as const,
      date: i.date,
      note: i.note?.trim() ? i.note : null,
    };
    const sell = newTx({
      ...common,
      assetId: from.id,
      type: "sell",
      quantity: i.fromQuantity,
      unitPrice: i.unitPrice,
    });
    const value = D.mul(i.fromQuantity, i.unitPrice);
    const buy = newTx({
      ...common,
      assetId: to.id,
      type: "buy",
      quantity: i.toQuantity,
      unitPrice: D.div(value, i.toQuantity),
    });
    db.transactions.push(sell, buy);
    return [sell, buy];
  },
  price_quote: ({ query }) => {
    const q = query as PriceQuery;
    const asset: Asset | undefined = q.assetId
      ? db.assets.find((a) => a.id === q.assetId)
      : {
          id: "",
          walletId: "",
          kind: q.kind ?? "crypto",
          coinId: q.coinId,
          symbol: (q.symbol ?? "").toUpperCase(),
          name: q.symbol ?? "",
          image: null,
          manualPrice: null,
          manualPriceCurrency: null,
        };
    return asset ? assetPrice(asset, q.currency) : null;
  },
  transfer: ({ input }) => {
    const i = input as TransferInput;
    const from = db.assets.find((a) => a.id === i.fromAssetId) ?? fail("not_found");
    const pos = position(from.id);
    if (D.cmp(i.quantity, pos.quantity) > 0) fail("tx.insufficient_quantity", "quantity");
    let to = db.assets.find(
      (a) => a.walletId === i.toWalletId && a.coinId === from.coinId && a.symbol === from.symbol,
    );
    if (!to) {
      to = { ...from, id: nextId("a"), walletId: i.toWalletId };
      db.assets.push(to);
    }
    const transferId = nextId("x");
    const out = newTx({
      assetId: from.id,
      type: "transfer_out",
      quantity: i.quantity,
      fee: i.fee,
      feeCurrency: from.symbol,
      transferId,
      date: i.date,
      note: i.note,
    });
    const inn = newTx({
      assetId: to.id,
      type: "transfer_in",
      quantity: D.sub(i.quantity, i.fee),
      unitPrice: pos.avgCost,
      transferId,
      date: i.date,
      note: i.note,
    });
    db.transactions.push(out, inn);
    return [out, inn];
  },
  simulate_buy: ({ input }): BuySimulation | null => {
    const i = input as SimulateBuyInput;
    const cur = i.assetId ? position(i.assetId) : null;
    let price = i.unitPrice;
    let estimated = false;
    if (!price) {
      const coin = i.coinId ?? db.assets.find((a) => a.id === i.assetId)?.coinId;
      const q = coin ? db.quotes[coin] : undefined;
      price = q?.prices[i.currency.toLowerCase()] ?? null;
      estimated = true;
    }
    if (!price || D.sign(i.quantity) <= 0) return null;
    const cq = cur?.quantity ?? "0";
    const ca = cur?.avgCost ?? "0";
    const nq = D.add(cq, i.quantity);
    return {
      currentQuantity: cq,
      currentAvgCost: ca,
      newQuantity: nq,
      newAvgCost: D.div(D.add(D.add(D.mul(cq, ca), D.mul(i.quantity, price)), i.fee), nq)!,
      unitPrice: price,
      estimated,
    };
  },
  get_position: ({ assetId }) => position(assetId as string),

  refresh_quotes: ({ force }): RefreshResult => {
    const failCode = (globalThis as { __MOCK_QUOTES_ERROR__?: string }).__MOCK_QUOTES_ERROR__;
    if (failCode) {
      const r: RefreshResult = {
        updated: 0,
        failed: Object.values(db.quotes).map((q) => q.symbol.toUpperCase()),
        fromCache: false,
        fetchedAt: db.lastQuoteAt,
        errorCode: failCode,
        retryAfterSecs: 60,
        usedFallback: false,
      };
      emitLocal("quotes-updated", r);
      return r;
    }
    if (!force && Date.now() - lastRefresh < 60_000) {
      return {
        updated: 0,
        failed: [],
        fromCache: true,
        fetchedAt: db.lastQuoteAt,
        errorCode: null,
        retryAfterSecs: null,
        usedFallback: false,
      };
    }
    lastRefresh = Date.now();
    const now = new Date().toISOString();
    let k = 0;
    for (const q of Object.values(db.quotes)) {
      if (STABLE.has(q.symbol.toUpperCase())) {
        q.fetchedAt = now;
        continue;
      }
      const f = ["1.004", "0.996", "1.002", "0.999", "1.006"][k++ % 5];
      for (const c of Object.keys(q.prices)) q.prices[c] = D.round(D.mul(q.prices[c], f), 2);
      q.fetchedAt = now;
    }
    db.lastQuoteAt = now;
    const r: RefreshResult = {
      updated: Object.keys(db.quotes).length,
      failed: [],
      fromCache: false,
      fetchedAt: now,
      errorCode: null,
      retryAfterSecs: null,
      usedFallback: false,
    };
    emitLocal("quotes-updated", r);
    const rb = rebalance("w-binance");
    if (rb.suggestion && !rb.dismissed) emitLocal("rebalance-suggested", { walletId: "w-binance" });
    return r;
  },
  search_catalog: ({ query }) => {
    const q = String(query).trim().toLowerCase();
    if (!q) return CATALOG.slice(0, 10);
    return CATALOG.filter(
      (c) => c.symbol.includes(q) || c.name.toLowerCase().includes(q) || c.id.includes(q),
    ).slice(0, 20);
  },
  fetch_quote: () => true,
  get_candles: ({ coinId, interval, before, inBase }) =>
    candlesFor(coinId as string, interval as CandleInterval, before as string | null, inBase === true),

  get_chart_indicators: () => ({ ...indicators }),
  save_chart_indicators: ({ changes }) => {
    indicators = { ...indicators, ...(changes as Record<string, unknown>) };
  },
  list_drawings: ({ coinId }) => drawings.filter((d) => d.coinId === coinId),
  save_drawing: ({ drawing }) => {
    const d = drawing as ChartDrawing;
    const i = drawings.findIndex((x) => x.id === d.id);
    if (i < 0) drawings.push(d);
    else drawings[i] = d;
  },
  delete_drawing: ({ id }) => {
    drawings = drawings.filter((d) => d.id !== id);
  },

  get_rebalance: ({ walletId }) => rebalance(walletId as string),
  apply_rebalance: ({ walletId }) => {
    const r = rebalance(walletId as string);
    if (!r.suggestion) return [];
    const s = r.suggestion;
    const created: Transaction[] = s.legs.map((l) =>
      newTx({
        assetId: l.assetId,
        type: s.action,
        quantity: l.quantity,
        unitPrice: l.price,
        origin: "rebalance",
        note: "Rebalanceamento",
      }),
    );
    const w = db.wallets.find((x) => x.id === walletId)!;
    const cash = db.assets.find((a) => a.id === w.cashAssetIds[0]);
    if (cash) {
      const price = assetPrice(cash, db.settings.baseCurrency) ?? "1";
      created.push(
        newTx({
          assetId: cash.id,
          type: s.action === "buy" ? "sell" : "buy",
          quantity: D.round(D.div(s.amount, price)!, 8),
          unitPrice: price,
          origin: "rebalance",
          note: "Rebalanceamento",
        }),
      );
    }
    db.transactions.push(...created);
    return created;
  },
  dismiss_rebalance: ({ walletId }) => {
    db.dismissed[walletId as string] = true;
  },

  export_json: ({ path }) => path,
  export_tax_report_br: ({ path }) => path,
  // Simplified: holdings from the current positions (BRL cost), no disposals.
  tax_report_br: ({ year }): TaxReportBr => {
    const holdings: TaxHolding[] = [];
    const issues: TaxIssue[] = [];
    for (const w of db.wallets) {
      const assets = db.assets.filter((a) => a.walletId === w.id && a.kind !== "fiat");
      const held = assets.map((a) => ({ a, p: position(a.id) })).filter((x) => D.cmp(x.p.quantity, "0") > 0);
      if (held.length && w.taxRegime === "unset")
        issues.push({
          kind: "unset_regime",
          walletId: w.id,
          wallet: w.name,
          assetId: null,
          symbol: null,
          txId: null,
          date: null,
          currency: null,
        });
      for (const { a, p } of held)
        holdings.push({
          assetKey: a.coinId ?? a.symbol,
          symbol: a.symbol,
          name: a.name,
          regime: w.taxRegime,
          groupCode: a.symbol === "BTC" ? "01" : ["USDT", "USDC"].includes(a.symbol) ? "03" : "02",
          wallets: [w.name],
          quantityPrev: p.quantity,
          costPrev: p.totalCost,
          quantity: p.quantity,
          cost: p.totalCost,
          mandatory: D.cmp(p.totalCost, "5000") >= 0,
          description: `${p.quantity} ${a.symbol} (${a.name}) em ${w.name}.`,
        });
    }
    const zero = "0";
    return {
      year: year as number,
      selfCustodyForeign: db.settings.taxSelfCustodyForeign,
      holdings,
      months: Array.from({ length: 12 }, (_, i) => ({
        month: i + 1,
        nationalSales: zero,
        nationalGain: zero,
        overExemption: false,
        foreignSales: zero,
        foreignGain: zero,
        decriptoValue: zero,
        decriptoRequired: false,
        decriptoDeadline: null,
      })),
      disposals: [],
      foreignYearGain: zero,
      debts: [],
      income: [],
      incomeTotal: zero,
      issues,
      years: [new Date().getFullYear()],
      rulesDate: "2026-12-19",
    };
  },
  preview_import: ({ path }): ImportPreview => {
    if (String(path).includes("invalid"))
      return {
        valid: false,
        errors: [
          { path: "wallets[0].assets[2].transactions[5].quantity", message: '"abc" is not a decimal string' },
          { path: "schemaVersion", message: "required" },
        ],
        schemaVersion: null,
        exportedAt: null,
        appVersion: null,
        wallets: 0,
        assets: 0,
        transactions: 0,
        defiAccounts: 0,
        defiEvents: 0,
        walletNames: [],
      };
    return {
      valid: true,
      errors: [],
      schemaVersion: 2,
      exportedAt: new Date(Date.now() - 86_400_000).toISOString(),
      appVersion: "1.1.0",
      wallets: db.wallets.length,
      assets: db.assets.length,
      transactions: db.transactions.length,
      defiAccounts: db.defiAccounts.length,
      defiEvents: db.defiEvents.length,
      walletNames: db.wallets.map((w) => w.name),
    };
  },
  apply_import: ({ mode }): ImportResult => {
    if ((mode as ImportMode) === "replace") db = seed();
    return {
      backupPath: "/mock/backups/backup-" + new Date().toISOString().replace(/[:.]/g, "-") + ".json",
      wallets: db.wallets.length,
      transactions: db.transactions.length,
      defiEvents: db.defiEvents.length,
    };
  },
  preview_cmc_import: ({ walletId }): CmcPreview => {
    const assets = db.assets.filter((a) => a.walletId === walletId);
    const btc = assets.find((a) => a.symbol === "BTC");
    const day = 86_400_000;
    return {
      valid: true,
      errors: [],
      portfolioName: "Main",
      utcOffset: "UTC-3:00",
      priceCurrency: "USD",
      firstDate: new Date(Date.now() - 200 * day).toISOString(),
      lastDate: new Date(Date.now() - 3 * day).toISOString(),
      transactions: 9,
      tokens: [
        {
          symbol: "BTC",
          buys: 4,
          sells: 1,
          netQuantity: "0.035",
          priceMin: "58000",
          priceMax: "97000",
          existingAssetId: btc?.id ?? null,
          existingAssetName: btc?.name ?? null,
          candidates: [{ id: "bitcoin", symbol: "btc", name: "Bitcoin", image: null, rank: 1 }],
          duplicates: btc ? 1 : 0,
        },
        {
          symbol: "USDC",
          buys: 2,
          sells: 0,
          netQuantity: "500",
          priceMin: "1",
          priceMax: "1",
          existingAssetId: null,
          existingAssetName: null,
          candidates: [
            { id: "usd-coin", symbol: "usdc", name: "USDC", image: null, rank: 7 },
            { id: "bridged-usdc", symbol: "usdc", name: "Bridged USDC", image: null, rank: 900 },
          ],
          duplicates: 0,
        },
        {
          symbol: "ZZZ",
          buys: 2,
          sells: 0,
          netQuantity: "1200",
          priceMin: "0.03",
          priceMax: "0.18",
          existingAssetId: null,
          existingAssetName: null,
          candidates: [],
          duplicates: 0,
        },
      ],
      ignored: [{ kind: "transfer", count: 2 }],
    };
  },
  apply_cmc_import: ({ choices }): CmcImportResult => {
    const picked = (choices as CmcChoice[]).filter((c) => c.target !== "skip");
    return {
      backupPath: "/mock/backups/backup-cmc.json",
      transactions: picked.length * 2,
      duplicates: 1,
      assetsCreated: picked.filter((c) => c.target !== "existing").length,
    };
  },
  list_backups: (): BackupInfo[] => [
    ...(dbInfo.encrypted
      ? [
          {
            path: "/mock/backups/backup-2026-12-20.db",
            createdAt: new Date(Date.now() - 86_400_000).toISOString(),
            sizeBytes: 262144,
            encrypted: true,
          },
        ]
      : []),
    {
      path: "/mock/backups/backup-2026-12-01.json",
      createdAt: new Date(Date.now() - 4 * 86_400_000).toISOString(),
      sizeBytes: 18432,
      encrypted: false,
    },
  ],

  take_pending_file: () => null,
  database_info: (): DatabaseInfo => ({ ...dbInfo }),
  database_status: (): DatabaseStatus => dbStatus(),
  open_database: ({ password, recoveryKey }): DatabaseStatus => {
    if (recoveryKey) {
      if (syncKey(recoveryKey) !== syncKey(MOCK_DB_KEY)) fail("db.wrong_key");
    } else if (password) {
      if (password !== mockPassword) fail("db.wrong_password");
    } else if (closedDb) fail(closedDb === "vault" ? "db.no_key" : "db.password_needed");
    closedDb = null;
    return dbStatus();
  },
  use_other_database: ({ create }): DatabaseStatus => {
    if (!create) fail("db.none_in_folder");
    closedDb = null;
    return dbStatus();
  },
  new_database_key: () => MOCK_DB_KEY,
  save_database_key: () => null,
  encrypt_database: ({ password }): DatabaseInfo => {
    dbInfo = { ...dbInfo, encrypted: true, password: !!password };
    if (password) mockPassword = String(password);
    return { ...dbInfo };
  },
  decrypt_database: (): DatabaseInfo => {
    dbInfo = { ...dbInfo, encrypted: false, password: false };
    return { ...dbInfo };
  },
  set_database_password: ({ password }): DatabaseInfo => {
    dbInfo = { ...dbInfo, password: !!password };
    if (password) mockPassword = String(password);
    return { ...dbInfo };
  },
  database_recovery_key: () => MOCK_DB_KEY,
  delete_plain_backups: () => {
    const n = dbInfo.plainBackups;
    dbInfo = { ...dbInfo, plainBackups: 0 };
    return n;
  },
  restore_backup: ({ recoveryKey }) => {
    if (!recoveryKey) fail("db.backup_key_needed");
    if (syncKey(recoveryKey) !== syncKey(MOCK_OLD_DB_KEY)) fail("db.wrong_key");
    return null;
  },
  // Dev aid: localStorage.mockLocked = "1" starts the browser preview locked; "hold" also
  // makes the authentication fail as canceled, to keep the lock screen up.
  lock_status: () => typeof localStorage !== "undefined" && !!localStorage.getItem("mockLocked"),
  app_away: () => null,
  app_back: () => false,
  lock_now: () => {
    if (!db.settings.appLock) fail("lock.disabled");
    emitLocal("app-locked", { manual: true });
    return null;
  },
  authenticate_user: () =>
    typeof localStorage !== "undefined" && localStorage.getItem("mockLocked") === "hold"
      ? fail("lock.canceled")
      : null,
  move_database: ({ destDir }): DatabaseInfo => {
    const dir = String(destDir).replace(/\/+$/, "");
    const path = `${dir}/portfolio.db`;
    if (path === dbInfo.path) fail("db.same_location");
    dbInfo.path = path;
    dbInfo.isDefault = path === dbInfo.defaultPath;
    dbInfo.missingPath = null;
    return { ...dbInfo };
  },
  save_settings: ({ settings }) => {
    const s = settings as Settings;
    if (![0, 5, 15, 60].includes(s.autoRefreshMinutes))
      fail("settings.invalid_interval", "autoRefreshMinutes");
    if (D.cmp(s.healthFactorAlert, "1") < 0) fail("settings.hf_min", "healthFactorAlert");
    for (const u of Object.values(s.rpcUrls))
      if (u && !u.startsWith("https://")) fail("settings.https_only", "rpcUrls");
    db.settings = s;
    return s;
  },
  set_api_key: ({ provider, key }) => {
    db.apiKeys[provider as string] = !!key;
  },
  has_api_key: ({ provider }) => !!db.apiKeys[provider as string],

  save_defi_account: ({ input }) => {
    const i = input as DefiAccountInput;
    const addr = i.address.trim();
    const isEns = /^[a-z0-9-]+(\.[a-z0-9-]+)*\.eth$/i.test(addr);
    if (!/^0x[0-9a-fA-F]{40}$/.test(addr) && !isEns) fail("defi.invalid_address", "address");
    if (i.chains.length !== 1) fail("defi.one_chain", "chains");
    const resolved = isEns ? "0x0000000000000000000000000000000000000001" : addr;
    if (
      db.defiAccounts.some(
        (a) =>
          a.id !== i.id && a.address.toLowerCase() === resolved.toLowerCase() && a.chains[0] === i.chains[0],
      )
    )
      fail("defi.duplicate_account", "chains");
    const prev = db.defiAccounts.find((a) => a.id === i.id);
    // Another address or network is another position: forget what was read.
    if (prev && (prev.address.toLowerCase() !== resolved.toLowerCase() || prev.chains[0] !== i.chains[0])) {
      db.defiEvents = db.defiEvents.filter((e) => e.accountId !== prev.id);
      delete db.snapshots[prev.id];
      prev.lastSyncedBlock = {};
      prev.lastSyncedAt = null;
      prev.historyStart = null;
    }
    const kept =
      prev && prev.address.toLowerCase() === resolved.toLowerCase() && prev.chains[0] === i.chains[0];
    const acc: DefiAccount = {
      id: i.id ?? nextId("d"),
      protocol: "aave-v3",
      address: resolved,
      ens: isEns ? addr : null,
      label: i.label || addr,
      chains: i.chains,
      displayUnits: i.displayUnits,
      lastSyncedBlock: {},
      lastSyncedAt: null,
      historyStart: kept ? prev.historyStart : i.skipPastHistory ? new Date().toISOString() : null,
      targetLeverage: prev?.targetLeverage ?? null,
      reserveUsd: prev?.reserveUsd ?? null,
    };
    const idx = db.defiAccounts.findIndex((a) => a.id === acc.id);
    if (idx >= 0)
      db.defiAccounts[idx] = {
        ...db.defiAccounts[idx],
        ...acc,
        lastSyncedBlock: db.defiAccounts[idx].lastSyncedBlock,
        lastSyncedAt: db.defiAccounts[idx].lastSyncedAt,
      };
    else db.defiAccounts.push(acc);
    return acc;
  },
  // The demo has no chain to read: a new address is an empty position with no history.
  probe_defi_account: ({ address }): DefiProbe => {
    const a = (address as string).trim().toLowerCase();
    const acc = db.defiAccounts.find((x) => x.address.toLowerCase() === a || x.ens?.toLowerCase() === a);
    const snap = acc ? db.snapshots[acc.id] : undefined;
    return {
      hasPosition: !!snap && snap.supplies.length + snap.borrows.length > 0,
      hasHistory: !!acc && db.defiEvents.some((e) => e.accountId === acc.id),
    };
  },
  delete_defi_account: ({ id }) => {
    db.defiAccounts = db.defiAccounts.filter((a) => a.id !== id);
    db.defiEvents = db.defiEvents.filter((e) => e.accountId !== id);
    delete db.snapshots[id as string];
  },
  sync_defi: ({ accountId }): SyncResult => {
    const acc = db.defiAccounts.find((a) => a.id === accountId) ?? fail("not_found");
    const now = new Date().toISOString();
    acc.lastSyncedAt = now;
    acc.lastSyncedBlock = { ethereum: 26565100 };
    if (db.snapshots[acc.id]) db.snapshots[acc.id].fetchedAt = now;
    const r: SyncResult = {
      newEvents: 0,
      snapshotAt: now,
      source: "api",
      blocks: acc.lastSyncedBlock,
      errorCode: null,
      errorMessage: null,
    };
    emitLocal("defi-synced", { accountId: acc.id, result: r });
    return r;
  },
  get_defi_position: ({ accountId }) => defiView(accountId as string),
  set_defi_leverage_plan: ({ input }): DefiAccount => {
    const i = input as DefiLeveragePlanInput;
    if (i.targetLeverage !== null && (D.cmp(i.targetLeverage, "1") <= 0 || D.cmp(i.targetLeverage, "20") > 0))
      fail("defi.target_leverage_range", "targetLeverage");
    if (i.reserveUsd !== null && D.sign(i.reserveUsd) < 0) fail("defi.reserve_negative", "reserveUsd");
    const acc = db.defiAccounts.find((a) => a.id === i.accountId) ?? fail("not_found");
    acc.targetLeverage = i.targetLeverage;
    acc.reserveUsd = i.reserveUsd !== null && D.sign(i.reserveUsd) > 0 ? i.reserveUsd : null;
    return { ...acc };
  },
  classify_event: ({ input }): DefiEvent => {
    const i = input as ClassifyInput;
    const e = db.defiEvents.find((x) => x.id === i.eventId) ?? fail("not_found");
    if (i.classification === "expense" && !i.reason) fail("defi.reason_required", "reason");
    const sourceWalletId = i.classification === "own_capital" ? (i.sourceWalletId ?? null) : null;
    const sourceAmount = sourceWalletId ? (i.sourceAmount ?? null) : null;
    if (sourceAmount && D.cmp(sourceAmount, e.amount) < 0) fail("defi.source_amount_below", "sourceAmount");
    // Drop the previous outflow of this supply before checking the balance again.
    db.transactions = db.transactions.filter((t) => t.defiEventId !== e.id);
    if (sourceWalletId) {
      if (e.type !== "supply") fail("defi.source_only_supply", "sourceWalletId");
      const sym = e.asset.toUpperCase() === "WBTC" ? "BTC" : e.asset.toUpperCase();
      const asset =
        db.assets.find((a) => a.walletId === sourceWalletId && a.symbol === sym) ??
        fail("defi.source_asset_missing", "sourceWalletId");
      const pos = position(asset.id);
      if (D.cmp(sourceAmount ?? e.amount, pos.quantity) > 0)
        fail("defi.source_insufficient", "sourceWalletId");
      const fee = sourceAmount && D.cmp(sourceAmount, e.amount) > 0 ? D.sub(sourceAmount, e.amount) : null;
      db.transactions.push({
        ...newTx({
          assetId: asset.id,
          type: "transfer_out",
          quantity: e.amount,
          date: e.date,
          note: `Aave V3 ${e.chain} ${e.txHash}`,
        }),
        id: `${e.id}-out`,
        unitPrice: pos.avgCost,
        fee: fee ?? "0",
        feeCurrency: fee ? sym : null,
        origin: "aave_supply",
        defiEventId: e.id,
      });
    }
    e.classification = i.classification;
    e.reason = i.reason;
    e.note = i.note;
    e.destinationWalletId = i.destinationWalletId;
    if (e.type === "supply") {
      e.sourceWalletId = sourceWalletId;
      e.sourceAmount = sourceAmount;
    }
    e.reviewed = true;
    return e;
  },
  set_events_ignored: ({ eventIds, ignored }) => {
    let n = 0;
    for (const e of db.defiEvents)
      if ((eventIds as string[]).includes(e.id) && e.ignored !== ignored) {
        e.ignored = ignored as boolean;
        n++;
      }
    return n;
  },
  list_new_deposits: () =>
    db.defiEvents
      .filter((e) => !e.reviewed && !e.ignored && (e.type === "supply" || e.type === "borrow"))
      .sort((a, b) => b.date.localeCompare(a.date)),
  project_withdraw: ({ input }): ProjectWithdrawResult => {
    const i = input as ProjectWithdrawInput;
    const snap = db.snapshots[i.accountId] ?? fail("defi.no_snapshot");
    const m = snap.markets[0];
    const coll = D.sum(snap.supplies.map((s) => s.usd));
    const debt = D.sum(snap.borrows.map((s) => s.usd));
    if (D.sign(debt) === 0) return { current: null, projected: null, belowAlert: false };
    const price = snap.supplies.find((s) => s.asset === i.asset)?.usdPerToken ?? "0";
    const projected = D.max(
      "0",
      D.div(D.mul(D.sub(coll, D.mul(i.amount, price)), m.liquidationThreshold), debt)!,
    );
    return {
      current: m.healthFactor,
      projected: D.round(projected, 4),
      belowAlert: D.cmp(projected, db.settings.healthFactorAlert) < 0,
    };
  },
  create_adjustment: ({ accountId, line }): DefiEvent => {
    const l = line as ReconciliationLine;
    const e: DefiEvent = {
      id: nextId("e"),
      accountId: accountId as string,
      chain: l.chain,
      market: "",
      txHash: "adjustment",
      logIndex: 0,
      type: "adjustment",
      asset: l.asset,
      assetAddress: null,
      amount: l.difference,
      valueUsdAtDate: null,
      debtAsset: null,
      debtAmount: null,
      isDebt: l.isDebt,
      date: new Date().toISOString(),
      classification: "ignored",
      reviewed: false,
      reason: null,
      note: null,
      borrowRoundId: null,
      destinationWalletId: null,
      sourceWalletId: null,
      sourceAmount: null,
      ignored: false,
    };
    db.defiEvents.push(e);
    return e;
  },
};

// Dev aid: localStorage.mockUpdate = "1" makes the preview report a newer release.
handlers.check_for_update = ({ force }) => {
  if (!force && !db.settings.checkUpdates) return null;
  const on = typeof localStorage !== "undefined" && localStorage.getItem("mockUpdate");
  return on
    ? {
        current: "1.13.2",
        version: "1.14.0",
        url: "https://github.com/jdcarvalho/urutau-ledger-defi/releases/tag/v1.14.0",
        publishedAt: "2026-12-20T12:00:00Z",
        notes: "### Added\n- Sample release notes",
        canInstall: on !== "download-only",
      }
    : null;
};
// localStorage.mockUpdateFail = "1" makes the install fail (e.g. a bad signature).
export const installedUpdates: string[] = [];
handlers.install_update = async () => {
  emitLocal("update-progress", { downloaded: 512 * 1024, total: 1024 * 1024 });
  await new Promise((r) => setTimeout(r, 10));
  if (typeof localStorage !== "undefined" && localStorage.getItem("mockUpdateFail"))
    fail("update_install_failed");
  emitLocal("update-progress", { downloaded: 1024 * 1024, total: 1024 * 1024 });
  installedUpdates.push("1.14.0");
};
export const openedUrls: string[] = [];
handlers.open_external = ({ url }) => {
  openedUrls.push(url as string);
};

// Urutau Sync: the preview keeps the status in memory. A new account waits for the payment
// until "Pagar assinatura" is used; joining accepts the sample account with the sample key.
export const MOCK_SYNC_KEY = "URUTAU-K7QM-4XRT-9BWD-2HNE-6YCP-3FA8-GMVJ";
export const MOCK_SYNC_ACCOUNT = "4821730596142087";
const syncOff = () => ({
  enabled: false,
  account: null as string | null,
  device: null as string | null,
  lastSyncAt: null as string | null,
  lastError: null as string | null,
  pending: 0,
  waiting: 0,
});
let urutauSync = syncOff();
/** The key's 28 characters, read like the engine does (no check of the check characters). */
const syncKey = (key: unknown) =>
  String(key ?? "")
    .toUpperCase()
    .replace(/[\s\-_]/g, "")
    .replace(/^URUTAU/, "");
handlers.urutau_sync_status = () => urutauSync;
handlers.urutau_sync_new_key = () => MOCK_SYNC_KEY;
handlers.urutau_sync_subscribe = ({ recoveryKey }) => {
  if (urutauSync.enabled) fail("sync.already_on");
  if (syncKey(recoveryKey).length !== 28) fail("sync.key_length");
  urutauSync = {
    ...syncOff(),
    enabled: true,
    account: MOCK_SYNC_ACCOUNT,
    device: "d-preview00001",
    lastError: "sync.inactive",
  };
  return urutauSync;
};
handlers.urutau_sync_join = ({ account, recoveryKey }) => {
  if (urutauSync.enabled) fail("sync.already_on");
  const digits = String(account ?? "").replace(/\D/g, "");
  if (!/^[1-9]\d{15}$/.test(digits)) fail("sync.bad_account", "account");
  if (syncKey(recoveryKey).length !== 28) fail("sync.key_length");
  if (digits !== MOCK_SYNC_ACCOUNT) fail("sync.no_account");
  if (syncKey(recoveryKey) !== syncKey(MOCK_SYNC_KEY)) fail("sync.wrong_key");
  urutauSync = {
    ...syncOff(),
    enabled: true,
    account: digits,
    device: "d-preview00002",
    lastSyncAt: new Date().toISOString(),
  };
  return urutauSync;
};
handlers.urutau_sync_pay = () => {
  if (!urutauSync.enabled) fail("sync.off");
  // The preview pretends the payment went through.
  urutauSync = { ...urutauSync, lastError: null, lastSyncAt: new Date().toISOString() };
};
handlers.urutau_sync_now = () => {
  if (!urutauSync.enabled) fail("sync.off");
  urutauSync = { ...urutauSync, lastSyncAt: new Date().toISOString() };
  const run = { sent: 0, applied: 0, skipped: 0, waiting: 0 };
  emitLocal("urutau-synced", { status: urutauSync, run });
  return run;
};
handlers.urutau_sync_disable = () => {
  urutauSync = syncOff();
  return urutauSync;
};
/** Phones linked in the preview. The web app counts as open; tests can close it. */
export const mockPhones = {
  available: true,
  phones: [] as { id: string; platform: string | null; linkedAt: string; lastSeenAt: string | null }[],
  pending: null as string | null,
  /** What a phone that reads the code does. */
  claim() {
    if (!this.pending) return;
    this.phones.push({
      id: this.pending,
      platform: "iphone",
      linkedAt: new Date().toISOString(),
      lastSeenAt: null,
    });
    this.pending = null;
  },
};
let linkCount = 0;
handlers.urutau_sync_phones = () => {
  if (!urutauSync.enabled) fail("sync.off");
  return { available: mockPhones.available, phones: [...mockPhones.phones] };
};
handlers.urutau_sync_link_phone = () => {
  if (!urutauSync.enabled) fail("sync.off");
  if (urutauSync.lastError === "sync.inactive") fail("sync.inactive");
  mockPhones.pending = `phone-${++linkCount}`;
  const code = "URUTAU-LINK-K7QM-4XRT-9BWD-2HNE-6YCP-3FA8-GMVJ";
  return {
    id: mockPhones.pending,
    code,
    url: `https://app.urutau.xyz/#vincular=${code}`,
    expiresIn: 180,
  };
};
handlers.urutau_sync_unlink_phone = ({ id }) => {
  if (mockPhones.pending === id) mockPhones.pending = null;
  mockPhones.phones = mockPhones.phones.filter((p) => p.id !== id);
};
handlers.urutau_sync_delete_account = () => {
  if (!urutauSync.enabled) fail("sync.off");
  urutauSync = syncOff();
  return urutauSync;
};

export async function mockInvoke(cmd: string, args: Args): Promise<unknown> {
  const h = handlers[cmd];
  if (!h) throw { code: "unknown", message: `mock: unknown command ${cmd}`, field: null };
  await new Promise((r) => setTimeout(r, cmd === "refresh_quotes" || cmd === "sync_defi" ? 350 : 0));
  return clone((await h(args)) ?? null);
}

export const mockCommands = Object.keys(handlers);
