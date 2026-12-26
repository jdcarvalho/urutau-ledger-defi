import { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { api } from "../api";
import type { PositionRow } from "../bindings/PositionRow";
import type { PositionStats } from "../bindings/PositionStats";
import type { Transaction } from "../bindings/Transaction";
import type { TxType } from "../bindings/TxType";
import { AssetChart } from "../components/AssetChart";
import { AssetLogo } from "../components/AssetLogo";
import { Change, Signed } from "../components/Change";
import { errorText } from "../errors";
import { confirmAction } from "../files";
import * as D from "../lib/decimal";
import { useApp, useFmt, type Route } from "../store";

export function AssetDetail({ route }: { route: Extract<Route, { kind: "asset" }> }) {
  const { t } = useTranslation();
  const { state, version, navigate, openDialog, run, reload, toast } = useApp();
  const f = useFmt();
  const [row, setRow] = useState<PositionRow | null>(null);
  const [positions, setPositions] = useState<Record<string, PositionStats>>({});
  const [txs, setTxs] = useState<Transaction[]>([]);
  // Year picked in the transactions list; null until someone picks one.
  const [txYear, setTxYear] = useState<number | "all" | null>(null);
  useEffect(() => setTxYear(null), [route.key, route.walletId]);

  useEffect(() => {
    let alive = true;
    api
      .getPortfolioView(route.walletId)
      .then((v) => alive && setRow(v.rows.find((r) => r.key === route.key) ?? null))
      .catch((e) => toast(errorText(e), "error"));
    api.listTransactions(route.assetIds).then((x) => alive && setTxs(x));
    Promise.all(route.assetIds.map((id) => api.getPosition(id).then((p) => [id, p] as const))).then(
      (ps) => alive && setPositions(Object.fromEntries(ps)),
    );
    return () => {
      alive = false;
    };
  }, [route, version, toast]);

  const assets = state?.assets ?? [];
  const walletOf = (assetId: string) => {
    const a = assets.find((x) => x.id === assetId);
    return state?.wallets.find((w) => w.id === a?.walletId);
  };

  // P&L of each transaction in the base currency: buys against the current price (open),
  // sells against the average cost at the time of the sale (realized).
  const txPnl = useMemo(() => {
    const out = new Map<string, { value: string; pct: string | null; realized: boolean }>();
    for (const tx of txs) {
      const info = positions[tx.assetId]?.txPnl.find((x) => x.txId === tx.id);
      if (!info) continue;
      let value: string | null = null;
      if (info.realized !== null) value = info.realized;
      else if (info.cost !== null && row?.price) value = D.sub(D.mul(tx.quantity, row.price), info.cost);
      if (value === null) continue;
      const ratio = info.cost !== null && D.sign(info.cost) !== 0 ? D.div(value, info.cost) : null;
      out.set(tx.id, {
        value,
        pct: ratio === null ? null : D.mul(ratio, "100"),
        realized: info.realized !== null,
      });
    }
    return out;
  }, [txs, positions, row?.price]);

  // Years with transactions (newest first) and the visible transactions grouped by month, in
  // the order they come from the backend (newest first).
  const txYears = useMemo(
    () => [...new Set(txs.map((tx) => txLocalDate(tx.date).getFullYear()))].sort((a, b) => b - a),
    [txs],
  );
  // Only the latest year at first; null shows them all.
  const year = txYear === "all" ? null : txYear && txYears.includes(txYear) ? txYear : (txYears[0] ?? null);
  const txMonths = useMemo(() => {
    const groups: { key: string; label: string; txs: Transaction[] }[] = [];
    for (const tx of txs) {
      const d = txLocalDate(tx.date);
      if (year !== null && d.getFullYear() !== year) continue;
      const key = `${d.getFullYear()}-${d.getMonth()}`;
      let g = groups[groups.length - 1];
      if (!g || g.key !== key) {
        const label = d.toLocaleDateString(f.locale, { month: "long", year: "numeric" });
        g = { key, label: label.charAt(0).toLocaleUpperCase(f.locale) + label.slice(1), txs: [] };
        groups.push(g);
      }
      g.txs.push(tx);
    }
    return groups;
  }, [txs, year, f.locale]);

  const removeTx = async (tx: Transaction) => {
    if (!(await confirmAction(t("tx.deleteConfirm")))) return;
    const ok = await run(() => api.deleteTransaction(tx.id).then(() => true), t("tx.deleted"));
    if (ok) await reload();
  };

  return (
    <div className="asset-detail">
      <button className="link" onClick={() => navigate({ kind: "portfolio", walletId: route.walletId })}>
        ← {t("asset.back")}
      </button>
      <header className="asset-head">
        <AssetLogo symbol={route.symbol} image={row?.image} size={36} />
        <div>
          <h2>
            {row?.name ?? route.symbol} <span className="muted">{route.symbol}</span>
          </h2>
          <div className="price-line">
            <span className="big num">{f.price(row?.price)}</span>
            <span className="muted">1h</span> <Change value={row?.change1h} />
            <span className="muted">24h</span> <Change value={row?.change24h} />
            <span className="muted">7d</span> <Change value={row?.change7d} />
            {row?.marketCap && (
              <span className="muted">
                {t("asset.marketCap")}: {f.compact(row.marketCap, "USD")}
              </span>
            )}
          </div>
        </div>
        <span className="grow" />
        <button
          className="btn primary"
          onClick={() =>
            openDialog({ kind: "tx", opts: { assetId: route.assetIds[0], walletId: route.walletId } })
          }
        >
          + {t("toolbar.newTransaction")}
        </button>
      </header>

      {route.coinId && <AssetChart key={route.coinId} coinId={route.coinId} symbol={route.symbol} />}

      {row && (
        <section className="card summary">
          <div className="stat">
            <span className="stat-label">{t("asset.position")}</span>
            <span className="stat-value num">
              {f.crypto(row.quantity)} {row.symbol}
            </span>
            <span className="stat-sub num">{f.fiat(row.value)}</span>
          </div>
          <div className="stat">
            <span className="stat-label">{t("asset.avgCost")}</span>
            <span className="stat-value num">
              {f.privacy ? "••••" : f.price(row.avgCost)}
              {row.hasEstimates && <span className="badge est">{t("table.estimated")}</span>}
            </span>
            <span className="stat-sub num">
              {t("asset.totalCost")}: {f.fiat(row.totalCost)}
            </span>
          </div>
          <div className="stat">
            <span className="stat-label">{t("asset.unrealized")}</span>
            <span className="stat-value num">
              <Signed value={row.unrealizedPnl}>{f.signedFiat(row.unrealizedPnl)}</Signed>
            </span>
            <Change value={row.pnlPct} />
          </div>
          <div className="stat">
            <span className="stat-label">{t("asset.realized")}</span>
            <span className="stat-value num">
              <Signed value={row.realizedPnl}>{f.signedFiat(row.realizedPnl)}</Signed>
            </span>
          </div>
        </section>
      )}

      {route.assetIds.length > 0 && (
        <section className="card">
          <h3 className="card-title">{t("asset.perWallet")}</h3>
          <table className="mini">
            <thead>
              <tr>
                <th>{t("asset.wallet")}</th>
                <th className="num">{t("table.quantity")}</th>
                <th className="num">{t("table.avgCost")}</th>
                <th className="num">{t("tx.own")}</th>
                <th className="num">{t("tx.leverage")}</th>
                <th className="num">{t("asset.realized")}</th>
              </tr>
            </thead>
            <tbody>
              {route.assetIds.map((id) => {
                const p = positions[id];
                const w = walletOf(id);
                return (
                  <tr key={id}>
                    <td>
                      <span className="dot" style={{ background: w?.color }} aria-hidden="true" /> {w?.name}
                    </td>
                    <td className="num">{f.crypto(p?.quantity)}</td>
                    <td className="num">{f.privacy ? "••••" : f.price(p?.avgCost)}</td>
                    <td className="num">{f.crypto(p?.ownQuantity)}</td>
                    <td className="num">{f.crypto(p?.leverageQuantity)}</td>
                    <td className="num">
                      <Signed value={p?.realizedPnl}>{f.signedFiat(p?.realizedPnl)}</Signed>
                      {p?.oversold && (
                        <span className="badge warn" title={t("asset.oversold")}>
                          !
                        </span>
                      )}
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </section>
      )}

      <section className="card">
        <div className="txs-head">
          <h3 className="card-title">{t("asset.transactions")}</h3>
          {txYears.length > 1 && (
            <div className="seg small" role="radiogroup" aria-label={t("asset.txYear")}>
              <button
                role="radio"
                aria-checked={year === null}
                className={year === null ? "on" : ""}
                onClick={() => setTxYear("all")}
              >
                {t("asset.allYears")}
              </button>
              {txYears.map((y) => (
                <button
                  key={y}
                  role="radio"
                  aria-checked={year === y}
                  className={year === y ? "on" : ""}
                  onClick={() => setTxYear(y)}
                >
                  {y}
                </button>
              ))}
            </div>
          )}
        </div>
        {txs.length === 0 ? (
          <p className="muted">{t("asset.noTransactions")}</p>
        ) : (
          <table className="mini txs">
            <thead>
              <tr>
                <th>{t("tx.date")}</th>
                <th>{t("asset.type")}</th>
                <th>{t("asset.wallet")}</th>
                <th className="num">{t("tx.quantity")}</th>
                <th className="num">{t("tx.unitPrice")}</th>
                <th className="num">{t("asset.txPnl")}</th>
                <th>{t("asset.funding")}</th>
                <th>{t("tx.note")}</th>
                <th />
              </tr>
            </thead>
            {txMonths.map((m) => (
              <tbody key={m.key}>
                <tr className="tx-month">
                  <th colSpan={9}>
                    {m.label} <span className="muted">· {t("asset.txCount", { count: m.txs.length })}</span>
                  </th>
                </tr>
                {m.txs.map((tx) => (
                  <tr key={tx.id} className={`tx-row tx-${txDirection(tx.type)}`}>
                    <td>{f.date(tx.date)}</td>
                    <td>
                      <span className={`tx-type tx-${txDirection(tx.type)}`}>
                        <span className="tx-arrow" aria-hidden="true">
                          {TX_ARROW[txDirection(tx.type)]}
                        </span>
                        {t(`tx.types.${tx.type}`)}
                      </span>
                      {tx.origin && tx.origin !== "manual" && (
                        <span className="badge subtle">{t(`tx.origin.${tx.origin}`)}</span>
                      )}
                    </td>
                    <td>{walletOf(tx.assetId)?.name}</td>
                    <td className={`num tx-qty tx-${txDirection(tx.type)}`}>
                      {TX_SIGN[txDirection(tx.type)]}
                      {f.crypto(tx.quantity)}
                    </td>
                    <td className="num">
                      {f.privacy ? "••••" : f.price(tx.unitPrice, tx.priceCurrency)}
                      {tx.priceSource === "market_estimate" && (
                        <span className="badge est">{t("table.estimated")}</span>
                      )}
                    </td>
                    <td className="num tx-pnl">
                      {(() => {
                        const p = txPnl.get(tx.id);
                        if (!p) return "—";
                        return (
                          <span title={t(p.realized ? "asset.txPnlRealized" : "asset.txPnlOpen")}>
                            <Signed value={p.value}>{f.signedFiat(p.value)}</Signed>
                            {p.pct !== null && <Change value={p.pct} className="small" />}
                          </span>
                        );
                      })()}
                    </td>
                    <td>
                      <span className={`chip-static ${tx.fundingSource}`}>{t(`tx.${tx.fundingSource}`)}</span>
                    </td>
                    <td className="muted ellipsis">{tx.note}</td>
                    <td className="actions-cell">
                      <div className="row-actions">
                        {(tx.type === "buy" || tx.type === "sell" || tx.type === "adjustment") &&
                          !tx.swapId && (
                            <button
                              className="icon-btn"
                              aria-label={t("common.edit")}
                              onClick={() => openDialog({ kind: "tx", opts: { edit: tx } })}
                            >
                              ✎
                            </button>
                          )}
                        <button
                          className="icon-btn"
                          aria-label={t("common.delete")}
                          onClick={() => void removeTx(tx)}
                        >
                          🗑
                        </button>
                      </div>
                    </td>
                  </tr>
                ))}
              </tbody>
            ))}
          </table>
        )}
      </section>
    </div>
  );
}

/** A transaction's date as a local Date; a bare date ("2026-12-19") is local midnight, not UTC. */
function txLocalDate(iso: string): Date {
  const day = /^(\d{4})-(\d{2})-(\d{2})$/.exec(iso);
  return day ? new Date(Number(day[1]), Number(day[2]) - 1, Number(day[3])) : new Date(iso);
}

type TxDirection = "in" | "out" | "neutral";

/** Buys and incoming transfers add to the position; sells and outgoing transfers remove from it. */
function txDirection(type: TxType): TxDirection {
  if (type === "buy" || type === "transfer_in") return "in";
  if (type === "sell" || type === "transfer_out") return "out";
  return "neutral";
}

const TX_ARROW: Record<TxDirection, string> = { in: "▲", out: "▼", neutral: "•" };
const TX_SIGN: Record<TxDirection, string> = { in: "+", out: "−", neutral: "" };
