import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { api } from "../api";
import type { Classification } from "../bindings/Classification";
import type { DefiAccount } from "../bindings/DefiAccount";
import type { DefiEvent } from "../bindings/DefiEvent";
import type { DefiPositionView } from "../bindings/DefiPositionView";
import type { MarketState } from "../bindings/MarketState";
import type { ProjectWithdrawResult } from "../bindings/ProjectWithdrawResult";
import type { ReservePosition } from "../bindings/ReservePosition";
import { Change, Signed } from "../components/Change";
import { errorText } from "../errors";
import * as D from "../lib/decimal";
import { ChainIcons } from "../components/ChainIcon";
import { Pager } from "../components/Pager";
import { shortAddress } from "../lib/format";
import { leverageView } from "../lib/leverage";
import { confirmAction } from "../files";
import { useApp, useFmt } from "../store";

export const LEVERAGE_REASONS = ["recompra_colateral", "compra_outro_ativo", "yield_outro_protocolo"];
/** Coin a reserve stands for in the wallets (WBTC → BTC), like the backend's normalize_symbol. */
export function reserveSymbol(asset: string): string {
  const u = asset.trim().toUpperCase();
  if (["WBTC", "CBBTC", "TBTC", "BTC.B", "LBTC"].includes(u)) return "BTC";
  if (["WETH", "WETH.E"].includes(u)) return "ETH";
  if (["WPOL", "WMATIC", "MATIC"].includes(u)) return "POL";
  if (["USDC.E", "USDBC"].includes(u)) return "USDC";
  return u;
}

/** Active wallets holding the coin of a reserve: the candidates for a supply's source wallet. */
export function useSourceWallets(asset: string) {
  const { state } = useApp();
  const sym = reserveSymbol(asset);
  const ids = new Set((state?.assets ?? []).filter((a) => a.symbol === sym).map((a) => a.walletId));
  return (state?.wallets ?? []).filter((w) => !w.archived && ids.has(w.id));
}

/** "Where did this supply come from?": none (outside the app) or one of the wallets. */
export function SourceWalletSelect({
  asset,
  value,
  onChange,
}: {
  asset: string;
  value: string | null;
  onChange: (walletId: string | null) => void;
}) {
  const { t } = useTranslation();
  const wallets = useSourceWallets(asset);
  return (
    <select
      className="input small"
      value={value ?? ""}
      aria-label={t("defi.sourceWallet")}
      title={t("defi.sourceHint")}
      onChange={(ev) => onChange(ev.target.value || null)}
    >
      <option value="">{t("defi.noSource")}</option>
      {wallets.map((w) => (
        <option key={w.id} value={w.id}>
          ← {w.name}
        </option>
      ))}
    </select>
  );
}

export const EXPENSE_REASONS = [
  "despesa_pessoal",
  "quitacao_divida_externa",
  "compra_de_bem",
  "reserva_emergencia",
  "outro",
];

const OPTIONS: Record<DefiEvent["type"], Classification[]> = {
  supply: ["own_capital", "leverage"],
  borrow: ["leverage", "expense"],
  repay: ["from_position", "new_capital"],
  withdraw: ["withdrawal"],
  liquidation: ["loss"],
  adjustment: ["ignored", "own_capital", "withdrawal"],
};

const EXPLORERS: Record<string, string> = {
  ethereum: "https://etherscan.io/tx/",
  arbitrum: "https://arbiscan.io/tx/",
  base: "https://basescan.org/tx/",
  polygon: "https://polygonscan.com/tx/",
  optimism: "https://optimistic.etherscan.io/tx/",
};

/** APY fraction → percent string ("0.0418" → "4.18"). */
const apyPct = (v: string) => D.mul(v, "100");

export function DefiPosition({ accountId }: { accountId: string }) {
  const { t } = useTranslation();
  const { version, settings, openDialog, reload, toast } = useApp();
  const f = useFmt();
  const [view, setView] = useState<DefiPositionView | null>(null);
  const [syncing, setSyncing] = useState(false);

  useEffect(() => {
    let alive = true;
    api
      .getDefiPosition(accountId)
      .then((v) => alive && setView(v))
      .catch((e) => toast(errorText(e), "error"));
    return () => {
      alive = false;
    };
  }, [accountId, version, toast]);

  const sync = async () => {
    setSyncing(true);
    try {
      const r = await api.syncDefi(accountId);
      if (r.errorCode)
        toast(errorText({ code: r.errorCode, message: r.errorMessage ?? r.errorCode }), "error");
      else toast(t("defi.synced", { count: r.newEvents }), "success");
      await reload();
    } catch (e) {
      toast(errorText(e), "error");
    } finally {
      setSyncing(false);
    }
  };

  if (!view) return <p className="muted pad">{t("common.loading")}</p>;
  const { account, snapshot, report } = view;
  const blocks = Object.entries(account.lastSyncedBlock).map(
    ([c, b]) => `${t(`defi.chainNames.${c}`, c)} #${Number(b)}`,
  );
  const hfLimit = settings?.healthFactorAlert ?? "1.5";

  return (
    <div className="defi">
      <div className="screen-head">
        <h2>
          <span className="badge aave">Aave V3</span> <ChainIcons chains={account.chains} size={20} />{" "}
          {account.label}
          <span className="muted mono small"> {account.ens ?? shortAddress(account.address)}</span>
        </h2>
        <span className="grow" />
        <span className="muted small">
          {account.lastSyncedAt
            ? blocks.length
              ? t("defi.lastSync", { block: blocks.join(", "), date: f.date(account.lastSyncedAt) })
              : t("defi.lastSyncTime", { date: f.date(account.lastSyncedAt) })
            : t("defi.neverSynced")}
          {snapshot && ` · ${t("defi.source", { source: snapshot.source.toUpperCase() })}`}
          {account.historyStart && ` · ${t("defi.historyFrom", { date: f.date(account.historyStart) })}`}
        </span>
        <button className="btn" onClick={() => openDialog({ kind: "defi", account })}>
          {t("common.edit")}
        </button>
        <button className="btn primary" onClick={() => void sync()} disabled={syncing} aria-busy={syncing}>
          {syncing ? <span className="spinner" aria-hidden="true" /> : "⛓"}{" "}
          {syncing ? t("defi.syncing") : t("defi.sync")}
        </button>
      </div>

      {report.noOwnCapital && <p className="callout warn">{t("defi.noOwnCapital")}</p>}
      {report.approximate && <p className="callout">{t("defi.approximate")}</p>}
      {report.missingPrices.length > 0 && (
        <p className="callout">{t("defi.missingPrices", { list: report.missingPrices.join(", ") })}</p>
      )}

      <div className="hf-row">
        <section className={`card hf ${view.healthFactorAlert ? "alert" : ""}`} aria-live="polite">
          <span className="stat-label">{t("defi.healthFactor")}</span>
          <span className="stat-value big num">
            {view.minHealthFactor ? f.num(view.minHealthFactor, 2) : t("defi.hfNone")}
          </span>
          {view.healthFactorAlert && (
            <strong className="down">⚠ {t("defi.hfAlert", { limit: f.num(hfLimit, 2) })}</strong>
          )}
        </section>
        <section className="card">
          <span className="stat-label">{t("defi.recovered")}</span>
          <span className="stat-value big num">{f.share(report.recoveredPct)}</span>
          <span className="bar wide" aria-hidden="true">
            <span style={{ width: `${Math.min(100, Number(report.recoveredPct))}%` }} />
          </span>
        </section>
        <section className="card">
          <span className="stat-label">{t("defi.usdTitle")}</span>
          <dl className="kv compact">
            <dt>{t("defi.entryCost")}</dt>
            <dd className="num">{f.fiat(report.entryCostUsd, "USD")}</dd>
            <dt>{t("defi.withdrawnUsd")}</dt>
            <dd className="num">{f.fiat(report.withdrawnUsd, "USD")}</dd>
            <dt>{t("defi.netWorthUsd")}</dt>
            <dd className="num">{f.fiat(report.netWorthUsd, "USD")}</dd>
            <dt>{t("defi.resultUsd")}</dt>
            <dd className="num">
              <Signed value={report.resultUsd}>{f.signedFiat(report.resultUsd, "USD")}</Signed>
            </dd>
          </dl>
        </section>
      </div>

      <div className="unit-cards">
        {report.units.map((u) => (
          <section key={u.unit} className="card unit-card" aria-label={u.unit}>
            <h3 className="card-title">{u.unit}</h3>
            <div className="unit-result">
              <Signed value={u.totalResult}>
                <span className="big num">{f.signedUnit(u.totalResult, u.unit)}</span>
              </Signed>{" "}
              <Change value={u.returnPct} />
            </div>
            <dl className="kv compact">
              <dt>{t("defi.netWorth")}</dt>
              <dd className="num">{f.unit(u.netWorth, u.unit)}</dd>
              <dt>{t("defi.contributed")}</dt>
              <dd className="num">{f.unit(u.contributed, u.unit)}</dd>
              <dt>{t("defi.withdrawn")}</dt>
              <dd className="num">{f.unit(u.withdrawn, u.unit)}</dd>
              <dt>{t("defi.capitalAtRisk")}</dt>
              <dd className="num">{f.unit(u.capitalAtRisk, u.unit)}</dd>
              <dt>{t("defi.realized")}</dt>
              <dd className="num">{f.unit(u.realizedProfit, u.unit)}</dd>
              <dt>{t("defi.unrealized")}</dt>
              <dd className="num">
                <Signed value={u.unrealizedProfit}>{f.signedUnit(u.unrealizedProfit, u.unit)}</Signed>
              </dd>
            </dl>
          </section>
        ))}
      </div>

      {!snapshot ? (
        <p className="callout">{t("defi.noSnapshot")}</p>
      ) : (
        <>
          <div className="two-col">
            <ReserveTable title={t("defi.supplies")} rows={snapshot.supplies} showCollateral />
            <ReserveTable title={t("defi.borrows")} rows={snapshot.borrows} />
          </div>
          <section className="card">
            <h3 className="card-title">{t("defi.markets")}</h3>
            <table className="mini">
              <thead>
                <tr>
                  <th>{t("defi.market")}</th>
                  <th className="num">{t("defi.healthFactor")}</th>
                  <th className="num">{t("defi.collateral")}</th>
                  <th className="num">{t("defi.borrows")}</th>
                  <th className="num">{t("defi.ltv")}</th>
                  <th className="num">{t("defi.liqThreshold")}</th>
                  <th className="num">{t("defi.netApy")}</th>
                </tr>
              </thead>
              <tbody>
                {snapshot.markets.map((m) => (
                  <tr key={m.chain + m.market}>
                    <td>
                      {m.marketName}{" "}
                      <span className="muted">({t(`defi.chainNames.${m.chain}`, m.chain)})</span>
                    </td>
                    <td
                      className={`num ${m.healthFactor && D.cmp(m.healthFactor, hfLimit) < 0 ? "down" : ""}`}
                    >
                      {m.healthFactor ? f.num(m.healthFactor, 2) : "∞"}
                    </td>
                    <td className="num">{f.fiat(m.totalCollateralUsd, "USD")}</td>
                    <td className="num">{f.fiat(m.totalDebtUsd, "USD")}</td>
                    <td className="num">{f.share(apyPct(m.ltv))}</td>
                    <td className="num">{f.share(apyPct(m.liquidationThreshold))}</td>
                    <td className="num">
                      <Change value={apyPct(m.netApy)} />
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </section>
          <LeveragePlan account={account} markets={snapshot.markets} />
          <WithdrawSimulator accountId={accountId} supplies={snapshot.supplies} />
        </>
      )}

      <Timeline view={view} onChanged={() => void reload()} />

      {view.reconciliation.length > 0 && (
        <section className="card">
          <h3 className="card-title">{t("defi.reconciliation")}</h3>
          <table className="mini">
            <thead>
              <tr>
                <th>{t("defi.asset")}</th>
                <th className="num">{t("defi.computed")}</th>
                <th className="num">{t("defi.onChain")}</th>
                <th className="num">{t("defi.difference")}</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {view.reconciliation.map((l) => (
                <tr key={`${l.chain}-${l.asset}-${l.isDebt}`}>
                  <td>
                    {l.asset} {l.isDebt && <span className="badge debt">{t("table.debt")}</span>}{" "}
                    <span className="muted">({t(`defi.chainNames.${l.chain}`, l.chain)})</span>
                  </td>
                  <td className="num">{f.crypto(l.computed)}</td>
                  <td className="num">{f.crypto(l.onChain)}</td>
                  <td className="num">{f.crypto(l.difference)}</td>
                  <td>
                    {l.isInterest ? (
                      <span className="badge ok">{t("defi.interest")}</span>
                    ) : (
                      <>
                        <span className="badge warn">{t("defi.gap")}</span>{" "}
                        <button
                          className="btn small"
                          onClick={async () => {
                            if (!(await confirmAction(t("defi.adjustmentConfirm")))) return;
                            try {
                              await api.createAdjustment(accountId, l);
                              toast(t("defi.adjustmentCreated"), "success");
                              await reload();
                            } catch (e) {
                              toast(errorText(e), "error");
                            }
                          }}
                        >
                          {t("defi.createAdjustment")}
                        </button>
                      </>
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </section>
      )}
    </div>
  );
}

function ReserveTable({
  title,
  rows,
  showCollateral,
}: {
  title: string;
  rows: ReservePosition[];
  showCollateral?: boolean;
}) {
  const { t } = useTranslation();
  const f = useFmt();
  return (
    <section className="card">
      <h3 className="card-title">{title}</h3>
      <table className="mini">
        <thead>
          <tr>
            <th>{t("defi.asset")}</th>
            <th className="num">{t("defi.amount")}</th>
            <th className="num">{t("defi.usd")}</th>
            <th className="num">{t("defi.apy")}</th>
          </tr>
        </thead>
        <tbody>
          {rows.map((r) => (
            <tr key={r.chain + r.market + r.asset}>
              <td>
                <strong>{r.asset}</strong>{" "}
                <span className="muted">{t(`defi.chainNames.${r.chain}`, r.chain)}</span>
                {showCollateral && r.isCollateral && (
                  <span className="badge subtle">{t("defi.collateral")}</span>
                )}
              </td>
              <td className="num">{f.crypto(r.amount)}</td>
              <td className="num">{f.fiat(r.usd, "USD")}</td>
              <td className="num">{f.share(apyPct(r.apy))}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </section>
  );
}

/** Decimal string → input text with the locale's decimal separator. */
/**
 * What left the source wallet for this supply, when more than the supplied amount: the rest was a
 * fee (a swap or bridge into the supplied token). Empty means the same amount.
 */
function SourceAmountInput({
  event: e,
  onSave,
}: {
  event: DefiEvent;
  onSave: (amount: string | null) => Promise<void>;
}) {
  const { t } = useTranslation();
  const f = useFmt();
  const sep = (1.5).toLocaleString(f.locale).charAt(1);
  const [text, setText] = useState(toInput(e.sourceAmount, sep));
  useEffect(() => setText(toInput(e.sourceAmount, sep)), [e.sourceAmount, sep]);
  const parsed = text.trim() ? D.parseInput(text) : null;
  const bad = text.trim() !== "" && (!parsed || D.cmp(parsed, e.amount) < 0);
  const fee = e.sourceAmount && D.cmp(e.sourceAmount, e.amount) > 0 ? D.sub(e.sourceAmount, e.amount) : null;
  const save = () => {
    if (bad) return;
    const same = parsed && e.sourceAmount ? D.cmp(parsed, e.sourceAmount) === 0 : !parsed && !e.sourceAmount;
    if (!same) void onSave(parsed && D.cmp(parsed, e.amount) === 0 ? null : parsed);
  };
  return (
    <span className="source-amount">
      <input
        className="input small num"
        inputMode="decimal"
        placeholder={toInput(e.amount, sep)}
        title={t("defi.sourceAmountHint")}
        aria-label={t("defi.sourceAmount")}
        aria-invalid={bad}
        value={text}
        onChange={(ev) => setText(ev.target.value)}
        onBlur={save}
        onKeyDown={(ev) => ev.key === "Enter" && (ev.target as HTMLInputElement).blur()}
      />
      {bad ? (
        <small className="error-text">{t("defi.sourceAmountBelow")}</small>
      ) : (
        <small className="muted">
          {fee ? t("defi.sourceFee", { fee: f.num(fee, 8), asset: e.asset }) : t("defi.sourceAmount")}
        </small>
      )}
    </span>
  );
}

function toInput(v: string | null, sep: string): string {
  if (!v) return "";
  return sep === "." ? v : v.replace(".", sep);
}

/**
 * Effective leverage, how much to repay to get back to the target and what the stablecoin
 * reserve buys (see lib/leverage). Target and reserve are saved on the account; the numbers
 * follow what is typed before saving, so the card also works as a what-if.
 */
function LeveragePlan({ account, markets }: { account: DefiAccount; markets: MarketState[] }) {
  const { t } = useTranslation();
  const { toast, reload } = useApp();
  const f = useFmt();
  const sep = (1.5).toLocaleString(f.locale).charAt(1);
  const [target, setTarget] = useState(toInput(account.targetLeverage, sep));
  const [reserve, setReserve] = useState(toInput(account.reserveUsd, sep));
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);

  useEffect(() => {
    setTarget(toInput(account.targetLeverage, sep));
    setReserve(toInput(account.reserveUsd, sep));
  }, [account.targetLeverage, account.reserveUsd, sep]);

  const withDebt = markets.filter((m) => D.isDecimal(m.totalDebtUsd) && D.sign(m.totalDebtUsd) > 0);
  if (!withDebt.length) return null;

  const targetDec = target.trim() ? D.parseInput(target) : null;
  const reserveDec = reserve.trim() ? D.parseInput(reserve) : null;
  const targetBad = target.trim() !== "" && !targetDec;
  const reserveBad = reserve.trim() !== "" && !reserveDec;
  const same = (a: string | null, b: string | null) => (a && b ? D.cmp(a, b) === 0 : !a && !b);
  const dirty = !same(targetDec, account.targetLeverage) || !same(reserveDec, account.reserveUsd);

  const save = async () => {
    setBusy(true);
    setErr(null);
    try {
      await api.setDefiLeveragePlan({
        accountId: account.id,
        targetLeverage: targetDec,
        reserveUsd: reserveDec,
      });
      toast(t("defi.plan.saved"), "success");
      await reload();
    } catch (e) {
      setErr(errorText(e));
    } finally {
      setBusy(false);
    }
  };
  const times = (v: string | null) => (v ? `${f.num(v, 2)}x` : "—");

  return (
    <section className="card lev-plan" aria-label={t("defi.plan.title")}>
      <h3 className="card-title">{t("defi.plan.title")}</h3>

      {withDebt.map((m) => {
        const v = leverageView({
          collateralUsd: m.totalCollateralUsd,
          debtUsd: m.totalDebtUsd,
          liquidationThreshold: m.liquidationThreshold,
          target: targetDec,
          reserveUsd: reserveDec,
        });
        if (!v) return null;
        const repay = v.target && D.sign(v.target.repay) > 0;
        return (
          <div key={m.chain + m.market}>
            {withDebt.length > 1 && (
              <h4 className="muted">
                {m.marketName} ({t(`defi.chainNames.${m.chain}`, m.chain)})
              </h4>
            )}
            <div className="lev-stats">
              <div className="lev-stat">
                <span className="stat-label">{t("defi.plan.effective")}</span>
                <span className="lev-value num">{times(v.leverage)}</span>
                {targetDec && (
                  <span className="stat-sub">{t("defi.plan.targetOf", { x: times(targetDec) })}</span>
                )}
              </div>
              <div className="lev-stat">
                <span className="stat-label">{t("defi.plan.dropToLiq")}</span>
                <span className="lev-value num">{f.share(v.dropToLiquidation)}</span>
                {v.reserve && (
                  <span className="stat-sub">
                    {v.reserve.dropToLiquidation
                      ? t("defi.plan.withReserve", { pct: f.share(v.reserve.dropToLiquidation) })
                      : t("defi.plan.noLiq")}
                  </span>
                )}
              </div>
              {v.target && (
                <div className={`lev-stat${repay ? " warn" : " ok"}`}>
                  <span className="stat-label">{t("defi.plan.repayToTarget")}</span>
                  <span className={`lev-value num${repay ? " down" : ""}`}>
                    {repay ? f.fiat(v.target.repay, "USD") : t("defi.plan.withinTarget")}
                  </span>
                  <span className="stat-sub">
                    {repay && `${t("defi.plan.repayDebt")} · `}
                    {t("defi.plan.targetHf", { hf: f.num(v.target.healthFactor, 2) })}
                  </span>
                </div>
              )}
              {v.reserve && (
                <div className="lev-stat">
                  <span className="stat-label">{t("defi.plan.realLeverage")}</span>
                  <span className="lev-value num">{times(v.reserve.realLeverage)}</span>
                  <span className="stat-sub">
                    {t("defi.plan.reservePct", { pct: f.share(v.reserve.pctOfDebt) })}
                    {v.reserve.defendedDrop &&
                      ` · ${t("defi.plan.defended", { pct: f.share(v.reserve.defendedDrop) })}`}
                  </span>
                </div>
              )}
            </div>
            {v.reserve?.shortfall && (
              <p className="callout warn small" role="note">
                {t("defi.plan.shortfall", { value: f.fiat(v.reserve.shortfall, "USD") })}
              </p>
            )}
          </div>
        );
      })}

      <form
        className="lev-form"
        onSubmit={(e) => {
          e.preventDefault();
          if (dirty && !targetBad && !reserveBad) void save();
        }}
      >
        <label className="field">
          <span>{t("defi.plan.target")}</span>
          <span className="input-unit">
            <input
              className="input num"
              inputMode="decimal"
              placeholder={(2.5).toLocaleString(f.locale)}
              value={target}
              onChange={(e) => setTarget(e.target.value)}
              aria-invalid={targetBad}
            />
            <span aria-hidden="true">x</span>
          </span>
        </label>
        <label className="field">
          <span>{t("defi.plan.reserve")}</span>
          <span className="input-unit">
            <input
              className="input num"
              inputMode="decimal"
              placeholder="0"
              value={reserve}
              onChange={(e) => setReserve(e.target.value)}
              aria-invalid={reserveBad}
            />
            <span aria-hidden="true">USD</span>
          </span>
        </label>
        <button className="btn primary" type="submit" disabled={!dirty || busy || targetBad || reserveBad}>
          {busy ? t("common.saving") : t("common.save")}
        </button>
        {err && (
          <span className="error-text" role="alert">
            {err}
          </span>
        )}
      </form>
      {!targetDec && !reserveDec && <p className="muted small">{t("defi.plan.empty")}</p>}
      <details className="lev-how">
        <summary>{t("defi.plan.howTitle")}</summary>
        <p className="muted small">{t("defi.plan.hint")}</p>
      </details>
    </section>
  );
}

function WithdrawSimulator({ accountId, supplies }: { accountId: string; supplies: ReservePosition[] }) {
  const { t } = useTranslation();
  const f = useFmt();
  const [asset, setAsset] = useState(supplies[0] ? `${supplies[0].chain}|${supplies[0].asset}` : "");
  const [amount, setAmount] = useState("");
  const [res, setRes] = useState<ProjectWithdrawResult | null>(null);
  const [err, setErr] = useState<string | null>(null);
  if (!supplies.length) return null;
  const amt = D.parseInput(amount);
  const simulate = async () => {
    if (!amt) return;
    const [chain, sym] = asset.split("|");
    try {
      setErr(null);
      setRes(await api.projectWithdraw({ accountId, chain, asset: sym, amount: amt }));
    } catch (e) {
      setErr(errorText(e));
    }
  };
  return (
    <section className="card">
      <h3 className="card-title">{t("defi.simulateWithdraw")}</h3>
      <div className="row-actions">
        <select
          className="input"
          value={asset}
          onChange={(e) => setAsset(e.target.value)}
          aria-label={t("defi.asset")}
        >
          {supplies.map((s) => (
            <option key={s.chain + s.asset} value={`${s.chain}|${s.asset}`}>
              {s.asset} ({s.chain})
            </option>
          ))}
        </select>
        <input
          className="input num"
          inputMode="decimal"
          value={amount}
          onChange={(e) => setAmount(e.target.value)}
          aria-label={t("defi.amount")}
          placeholder={t("defi.amount")}
        />
        <button className="btn" disabled={!amt} onClick={() => void simulate()}>
          {t("defi.simulate")}
        </button>
        {res && (
          <span className={res.belowAlert ? "down" : ""}>
            {t("defi.projectedHf", {
              current: res.current ? f.num(res.current, 2) : "∞",
              projected: res.projected ? f.num(res.projected, 2) : "∞",
            })}
            {res.belowAlert && <strong> ⚠ {t("defi.projectedBelow")}</strong>}
          </span>
        )}
        {err && <span className="error-text">{err}</span>}
      </div>
    </section>
  );
}

/** Events per page of the timeline: an active account has hundreds of them. */
const EVENTS_PER_PAGE = 50;

function Timeline({ view, onChanged }: { view: DefiPositionView; onChanged: () => void }) {
  const { t } = useTranslation();
  const f = useFmt();
  const { toast } = useApp();
  const restore = async (id: string) => {
    try {
      await api.setEventsIgnored([id], false);
      toast(t("defi.restored"));
      onChanged();
    } catch (err) {
      toast(errorText(err), "error");
    }
  };
  const splits = Object.fromEntries(view.report.splits.map((s) => [s.eventId, s]));
  const [picked, setPicked] = useState(0);
  const card = useRef<HTMLElement>(null);
  const total = view.events.length;
  // The list may have shrunk since the page was picked.
  const page = Math.min(picked, Math.max(0, Math.ceil(total / EVENTS_PER_PAGE) - 1));
  const pager = (onPage: (p: number) => void) => (
    <Pager page={page} pageSize={EVENTS_PER_PAGE} total={total} onPage={onPage} />
  );
  return (
    <section className="card" ref={card}>
      <div className="timeline-head">
        <h3 className="card-title">{t("defi.events")}</h3>
        {pager(setPicked)}
      </div>
      {view.events.length === 0 ? (
        <p className="muted">{t("defi.noEvents")}</p>
      ) : (
        <ol className="timeline">
          {view.events.slice(page * EVENTS_PER_PAGE, (page + 1) * EVENTS_PER_PAGE).map((e) => (
            <li
              key={e.id}
              className={`ev ev-${e.type} ${e.ignored ? "ignored" : e.reviewed ? "" : "unreviewed"}`}
            >
              <div className="ev-main">
                <span className="ev-date muted">{f.date(e.date)}</span>
                <strong className="ev-type">{t(`defi.eventTypes.${e.type}`)}</strong>
                <span className="num">
                  {f.crypto(e.amount)} {e.asset}
                </span>
                {e.debtAsset && (
                  <span className="muted num">
                    ({f.crypto(e.debtAmount)} {e.debtAsset})
                  </span>
                )}
                <span className="muted num">{e.valueUsdAtDate ? f.fiat(e.valueUsdAtDate, "USD") : ""}</span>
                {EXPLORERS[e.chain] && e.txHash.startsWith("0x") && (
                  <a
                    className="muted small"
                    href={`${EXPLORERS[e.chain]}${e.txHash}`}
                    target="_blank"
                    rel="noreferrer"
                    title={t("defi.explorer")}
                  >
                    {shortAddress(e.txHash)} ↗
                  </a>
                )}
              </div>
              {e.ignored ? (
                <div className="ev-class">
                  <span className="chip-static" title={t("defi.ignoredHint")}>
                    {t("defi.ignoredTag")}
                  </span>
                  <button className="btn small" onClick={() => void restore(e.id)}>
                    {t("defi.restore")}
                  </button>
                </div>
              ) : (
                <EventClassifier event={e} onChanged={onChanged} />
              )}
              {splits[e.id] && (
                <p className="muted small">
                  {t("defi.split", {
                    recovered: `${f.crypto(splits[e.id].recoveredAmount)} ${e.asset}`,
                    profit: `${f.crypto(splits[e.id].profitAmount)} ${e.asset}`,
                  })}
                </p>
              )}
            </li>
          ))}
        </ol>
      )}
      {pager((p) => {
        setPicked(p);
        card.current?.scrollIntoView?.({ block: "start" });
      })}
    </section>
  );
}

export function EventClassifier({ event: e, onChanged }: { event: DefiEvent; onChanged: () => void }) {
  const { t } = useTranslation();
  const { state, toast } = useApp();
  const [reason, setReason] = useState(e.reason ?? "");
  const [note, setNote] = useState(e.note ?? "");
  const [pendingExpense, setPendingExpense] = useState(false);
  const options = OPTIONS[e.type];
  const wallets = (state?.wallets ?? []).filter((w) => !w.archived);

  const classify = async (
    classification: Classification,
    extra: {
      reason?: string | null;
      destinationWalletId?: string | null;
      sourceWalletId?: string | null;
      sourceAmount?: string | null;
    } = {},
  ) => {
    try {
      await api.classifyEvent({
        eventId: e.id,
        classification,
        reason: extra.reason !== undefined ? extra.reason : reason || null,
        note: note || null,
        destinationWalletId:
          extra.destinationWalletId !== undefined ? extra.destinationWalletId : e.destinationWalletId,
        sourceWalletId: extra.sourceWalletId !== undefined ? extra.sourceWalletId : e.sourceWalletId,
        sourceAmount: extra.sourceAmount !== undefined ? extra.sourceAmount : e.sourceAmount,
      });
      setPendingExpense(false);
      onChanged();
    } catch (err) {
      toast(errorText(err), "error");
    }
  };

  const reasons = e.classification === "expense" || pendingExpense ? EXPENSE_REASONS : LEVERAGE_REASONS;

  return (
    <div className="ev-class">
      {options.length > 1 && (
        <div className="seg small" role="radiogroup" aria-label={t("defi.classification")}>
          {options.map((c) => (
            <button
              key={c}
              role="radio"
              aria-checked={e.classification === c && !pendingExpense}
              className={`${e.classification === c && !(pendingExpense && c !== "expense") ? "on" : ""} cls-${c}`}
              onClick={() => (c === "expense" && !reason ? setPendingExpense(true) : void classify(c))}
            >
              {t(`defi.classes.${c}`)}
            </button>
          ))}
        </div>
      )}
      {options.length === 1 && (
        <span className={`chip-static cls-${options[0]}`}>{t(`defi.classes.${options[0]}`)}</span>
      )}
      {e.type === "borrow" && (
        <>
          <select
            className="input small"
            value={reason}
            aria-label={t("defi.reason")}
            onChange={(ev) => {
              setReason(ev.target.value);
              if (pendingExpense && ev.target.value) void classify("expense", { reason: ev.target.value });
              else if (!pendingExpense && ev.target.value !== (e.reason ?? ""))
                void classify(e.classification, { reason: ev.target.value || null });
            }}
          >
            <option value="">{t("defi.reason")}…</option>
            {reasons.map((r) => (
              <option key={r} value={r}>
                {t(`defi.reasons.${r}`)}
              </option>
            ))}
          </select>
          {pendingExpense && <small className="error-text">{t("defi.reasonRequired")}</small>}
          <input
            className="input small"
            placeholder={t("defi.note")}
            aria-label={t("defi.note")}
            value={note}
            onChange={(ev) => setNote(ev.target.value)}
            onBlur={() => note !== (e.note ?? "") && void classify(e.classification)}
          />
        </>
      )}
      {e.type === "supply" && e.classification === "own_capital" && (
        <SourceWalletSelect
          asset={e.asset}
          value={e.sourceWalletId}
          onChange={(w) => void classify("own_capital", { sourceWalletId: w })}
        />
      )}
      {e.type === "supply" && e.classification === "own_capital" && e.sourceWalletId && (
        <SourceAmountInput event={e} onSave={(amount) => classify("own_capital", { sourceAmount: amount })} />
      )}
      {e.type === "withdraw" && (
        <select
          className="input small"
          value={e.destinationWalletId ?? ""}
          aria-label={t("defi.destination")}
          onChange={(ev) => void classify("withdrawal", { destinationWalletId: ev.target.value || null })}
        >
          <option value="">{t("defi.noDestination")}</option>
          {wallets.map((w) => (
            <option key={w.id} value={w.id}>
              → {w.name}
            </option>
          ))}
        </select>
      )}
    </div>
  );
}
