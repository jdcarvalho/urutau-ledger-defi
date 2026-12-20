import { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { api } from "../api";
import type { Settings } from "../bindings/Settings";
import type { TaxHolding } from "../bindings/TaxHolding";
import type { TaxIssue } from "../bindings/TaxIssue";
import type { TaxRegime } from "../bindings/TaxRegime";
import type { TaxReportBr } from "../bindings/TaxReportBr";
import type { Wallet } from "../bindings/Wallet";
import { errorText } from "../errors";
import { donationAddresses } from "../donations";
import { pickCsvToSave } from "../files";
import { useApp, useFmt } from "../store";

export const TAX_REGIMES: TaxRegime[] = [
  "unset",
  "exchange_br",
  "exchange_foreign",
  "self_custody",
  "ignored",
];

/** Time zones of Brazil (IANA). */
const BRAZIL_TIME_ZONES = new Set([
  "America/Sao_Paulo",
  "America/Bahia",
  "America/Fortaleza",
  "America/Recife",
  "America/Maceio",
  "America/Belem",
  "America/Araguaina",
  "America/Santarem",
  "America/Manaus",
  "America/Cuiaba",
  "America/Campo_Grande",
  "America/Porto_Velho",
  "America/Boa_Vista",
  "America/Rio_Branco",
  "America/Eirunepe",
  "America/Noronha",
]);

function systemTimeZone(): string {
  try {
    return Intl.DateTimeFormat().resolvedOptions().timeZone ?? "";
  } catch {
    return "";
  }
}

/**
 * The Brazilian income tax report is on by default for whoever looks Brazilian: base currency
 * BRL, Portuguese, or the computer's clock on a Brazilian time zone (many Brazilians track in
 * dollars, in English). Read locally; the user can always turn it off.
 */
export function taxReportEnabled(s: Settings, timeZone = systemTimeZone()): boolean {
  return (
    s.taxReport ??
    (s.baseCurrency === "BRL" || s.language.toLowerCase().startsWith("pt") || BRAZIL_TIME_ZONES.has(timeZone))
  );
}

/** Until May the declaration being prepared is about last year. */
export function defaultTaxYear(now = new Date()): number {
  return now.getMonth() < 5 ? now.getFullYear() - 1 : now.getFullYear();
}

export function TaxReport() {
  const { t } = useTranslation();
  const { state, settings, version, toast, run, reload, navigate, openDialog } = useApp();
  const f = useFmt();
  const [year, setYear] = useState(defaultTaxYear);
  const [report, setReport] = useState<TaxReportBr | null>(null);
  const [loading, setLoading] = useState(true);
  const [regimes, setRegimes] = useState<Record<string, TaxRegime>>({});
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    let alive = true;
    setLoading(true);
    api
      .taxReportBr(year)
      .then((r) => alive && setReport(r))
      .catch((e) => toast(errorText(e), "error"))
      .finally(() => alive && setLoading(false));
    return () => {
      alive = false;
    };
  }, [year, version, settings?.taxSelfCustodyForeign, toast]);

  const brl = (v: string) => f.fiat(v, "BRL");
  const unset = (report?.issues ?? []).filter((i) => i.kind === "unset_regime");
  const pending = (report?.issues ?? []).filter((i) => i.kind !== "unset_regime");
  const years = useMemo(() => {
    const ys = new Set([...(report?.years ?? []), defaultTaxYear(), year]);
    return [...ys].sort((a, b) => b - a);
  }, [report?.years, year]);

  const wallets: Wallet[] = (state?.wallets ?? []).filter(
    (w) => !w.archived || unset.some((i) => i.walletId === w.id),
  );
  const toClassify = wallets.filter((w) => (w.taxRegime ?? "unset") === "unset");
  const ignored = wallets.filter((w) => w.taxRegime === "ignored");

  const saveRegimes = async () => {
    setSaving(true);
    const changed = toClassify.filter((w) => (regimes[w.id] ?? "unset") !== "unset");
    const ok = await run(
      async () => {
        for (const w of changed) await api.updateWallet({ ...w, taxRegime: regimes[w.id] });
        return true;
      },
      t("tax.classifySaved", { count: changed.length }),
    );
    setSaving(false);
    if (ok) await reload();
  };

  const exportCsv = async () => {
    const path = await pickCsvToSave(t("tax.csvName", { year }));
    if (!path) return;
    await run(() => api.exportTaxReportBr(year, path), t("tax.exported"));
  };

  const copy = async (h: TaxHolding) => {
    try {
      await navigator.clipboard.writeText(h.description);
      toast(t("tax.copied"), "success");
    } catch (e) {
      toast(errorText(e), "error");
    }
  };

  const openIssue = (i: TaxIssue) => {
    const a = state?.assets.find((x) => x.id === i.assetId);
    if (!a) return;
    navigate({
      kind: "asset",
      key: a.id,
      assetIds: [a.id],
      coinId: a.coinId,
      symbol: a.symbol,
      walletId: a.walletId,
    });
  };

  const hasData = !!report && (report.holdings.length > 0 || report.disposals.length > 0);

  return (
    <div className="tax">
      <div className="screen-head">
        <h2>{t("tax.title")}</h2>
        <label className="field inline">
          <select
            className="input"
            style={{ width: "auto" }}
            aria-label={t("tax.year")}
            value={year}
            onChange={(e) => setYear(Number(e.target.value))}
          >
            {years.map((y) => (
              <option key={y} value={y}>
                {y}
              </option>
            ))}
          </select>
        </label>
        <span className="grow" />
        <button className="btn" disabled={!hasData} onClick={() => void exportCsv()}>
          {t("tax.exportCsv")}
        </button>
      </div>

      {hasData && donationAddresses().length > 0 && (
        <div className="callout donate-callout" role="note">
          <span className="grow">
            <strong>♥ {t("tax.donateTitle")}</strong> {t("tax.donateText")}
          </span>
          <button className="btn primary small" onClick={() => openDialog({ kind: "donate" })}>
            {t("tax.donateButton")}
          </button>
        </div>
      )}

      <p className="callout warn" role="note">
        {t("tax.disclaimer", { date: f.date(report?.rulesDate ?? null, false) })}
      </p>

      {ignored.length > 0 && (
        <p className="muted small">
          {t("tax.ignoredWallets", { names: ignored.map((w) => w.name).join(", ") })}
        </p>
      )}

      {toClassify.length > 0 && (unset.length > 0 || !hasData) && (
        <section className="card form" aria-label={t("tax.classifyTitle")}>
          <h3 className="card-title">{t("tax.classifyTitle")}</h3>
          <p className="muted small">{t("tax.classifyHint")}</p>
          <table className="mini">
            <tbody>
              {toClassify.map((w) => (
                <tr key={w.id}>
                  <td>
                    <span className="dot" style={{ background: w.color }} aria-hidden="true" /> {w.name}
                  </td>
                  <td>
                    <select
                      className="input"
                      aria-label={t("tax.regimeFor", { name: w.name })}
                      value={regimes[w.id] ?? "unset"}
                      onChange={(e) => setRegimes({ ...regimes, [w.id]: e.target.value as TaxRegime })}
                    >
                      {TAX_REGIMES.map((r) => (
                        <option key={r} value={r}>
                          {t(`tax.regimes.${r}`)}
                        </option>
                      ))}
                    </select>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
          <div>
            <button
              className="btn primary"
              disabled={saving || !toClassify.some((w) => (regimes[w.id] ?? "unset") !== "unset")}
              onClick={() => void saveRegimes()}
            >
              {saving ? t("common.saving") : t("tax.classifySave")}
            </button>
          </div>
        </section>
      )}

      {loading && !report ? (
        <p className="muted">{t("tax.loading")}</p>
      ) : !hasData ? (
        <p className="empty-row">{t("tax.empty", { year })}</p>
      ) : (
        report && (
          <>
            {pending.length > 0 && (
              <section className="card" aria-label={t("tax.pendingTitle")}>
                <h3 className="card-title">
                  {t("tax.pendingTitle")} <span className="badge warn">{pending.length}</span>
                </h3>
                <p className="muted small">{t("tax.pendingHint")}</p>
                <ul className="tax-issues">
                  {pending.map((i, n) => (
                    <li key={n}>
                      <span>
                        {t(`tax.issues.${i.kind}`, {
                          symbol: i.symbol ?? "",
                          wallet: i.wallet ?? "",
                          currency: i.currency ?? "",
                          date: i.date ? f.date(i.date, false) : "",
                        })}
                      </span>
                      {i.assetId && (
                        <button className="btn small" onClick={() => openIssue(i)}>
                          {t("tax.fix")}
                        </button>
                      )}
                    </li>
                  ))}
                </ul>
              </section>
            )}

            <section className="card" aria-label={t("tax.holdingsTitle", { year: report.year })}>
              <h3 className="card-title">{t("tax.holdingsTitle", { year: report.year })}</h3>
              <p className="muted small">{t("tax.holdingsHint")}</p>
              <div className="table-scroll">
                <table className="mini">
                  <thead>
                    <tr>
                      <th>{t("tax.code")}</th>
                      <th>{t("tax.asset")}</th>
                      <th>{t("tax.regime")}</th>
                      <th className="num">{t("tax.situation", { year: report.year - 1 })}</th>
                      <th className="num">{t("tax.situation", { year: report.year })}</th>
                      <th />
                    </tr>
                  </thead>
                  <tbody>
                    {report.holdings.map((h) => (
                      <tr key={`${h.assetKey}-${h.regime}`}>
                        <td className="mono">08 · {h.groupCode}</td>
                        <td>
                          <strong>{h.symbol}</strong>{" "}
                          <span className="muted small">{f.crypto(h.quantity)}</span>
                          {h.wallets.length > 0 && <div className="muted small">{h.wallets.join(", ")}</div>}
                        </td>
                        <td>{t(`tax.regimes.${h.regime}`)}</td>
                        <td className="num">{brl(h.costPrev)}</td>
                        <td className="num">{brl(h.cost)}</td>
                        <td>
                          {h.mandatory ? (
                            <span className="badge warn">{t("tax.mandatory")}</span>
                          ) : (
                            <span className="badge subtle">{t("tax.optional")}</span>
                          )}{" "}
                          <button className="btn small" onClick={() => void copy(h)} title={h.description}>
                            {t("tax.copy")}
                          </button>
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            </section>

            <section className="card" aria-label={t("tax.monthsTitle")}>
              <h3 className="card-title">{t("tax.monthsTitle")}</h3>
              <p className="muted small">{t("tax.monthsHint")}</p>
              <p className="muted small">{t("tax.decriptoHint")}</p>
              <div className="table-scroll">
                <table className="mini">
                  <thead>
                    <tr>
                      <th>{t("tax.month")}</th>
                      <th className="num">{t("tax.nationalSales")}</th>
                      <th className="num">{t("tax.nationalGain")}</th>
                      <th>{t("tax.status")}</th>
                      <th className="num">{t("tax.foreignSales")}</th>
                      <th className="num">{t("tax.foreignGain")}</th>
                      <th>{t("tax.decripto")}</th>
                    </tr>
                  </thead>
                  <tbody>
                    {report.months.map((m) => {
                      const any = Number(m.nationalSales) !== 0 || Number(m.foreignSales) !== 0;
                      return (
                        <tr key={m.month} className={any ? "" : "muted"}>
                          <td>{t(`tax.months.${m.month}`)}</td>
                          <td className="num">{brl(m.nationalSales)}</td>
                          <td className="num">{brl(m.nationalGain)}</td>
                          <td>
                            {Number(m.nationalSales) === 0 ? (
                              "—"
                            ) : m.overExemption ? (
                              <span className="badge warn">{t("tax.overExemption")}</span>
                            ) : (
                              <span className="badge ok">{t("tax.exempt")}</span>
                            )}
                          </td>
                          <td className="num">{brl(m.foreignSales)}</td>
                          <td className="num">{brl(m.foreignGain)}</td>
                          <td>
                            {m.decriptoDeadline ? (
                              <span className="badge warn" title={brl(m.decriptoValue)}>
                                {t("tax.decriptoDue", { date: f.date(m.decriptoDeadline, false) })}
                              </span>
                            ) : Number(m.decriptoValue) > 0 ? (
                              <span className="muted small">{brl(m.decriptoValue)}</span>
                            ) : (
                              "—"
                            )}
                          </td>
                        </tr>
                      );
                    })}
                  </tbody>
                  <tfoot>
                    <tr>
                      <td colSpan={5}>{t("tax.foreignYear")}</td>
                      <td className="num">
                        <strong>{brl(report.foreignYearGain)}</strong>
                      </td>
                      <td />
                    </tr>
                  </tfoot>
                </table>
              </div>
            </section>

            {report.disposals.length > 0 && (
              <details className="card">
                <summary className="card-title">
                  {t("tax.disposalsTitle", { count: report.disposals.length })}
                </summary>
                <div className="table-scroll">
                  <table className="mini">
                    <thead>
                      <tr>
                        <th>{t("tax.date")}</th>
                        <th>{t("tax.asset")}</th>
                        <th>{t("tax.wallet")}</th>
                        <th className="num">{t("tax.quantity")}</th>
                        <th className="num">{t("tax.saleValue")}</th>
                        <th className="num">{t("tax.cost")}</th>
                        <th className="num">{t("tax.gain")}</th>
                      </tr>
                    </thead>
                    <tbody>
                      {report.disposals.map((d) => (
                        <tr key={d.txId}>
                          <td>{f.date(d.date, false)}</td>
                          <td>
                            {d.symbol} {d.swap && <span className="badge subtle">swap</span>}
                            {d.liquidation && <span className="badge warn">{t("tax.liquidation")}</span>}
                          </td>
                          <td>
                            {d.wallet}{" "}
                            <span className="muted small">
                              · {t(d.treatment === "foreign" ? "tax.foreign" : "tax.national")}
                            </span>
                          </td>
                          <td className="num">{f.crypto(d.quantity)}</td>
                          <td className="num">{brl(d.saleValue)}</td>
                          <td className="num">{brl(d.cost)}</td>
                          <td className="num">{f.signedFiat(d.gain, "BRL")}</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              </details>
            )}

            {report.debts.length > 0 && (
              <section className="card" aria-label={t("tax.debtsTitle", { year: report.year })}>
                <h3 className="card-title">{t("tax.debtsTitle", { year: report.year })}</h3>
                <p className="muted small">{t("tax.debtsHint")}</p>
                <table className="mini">
                  <thead>
                    <tr>
                      <th>{t("tax.account")}</th>
                      <th>{t("tax.asset")}</th>
                      <th className="num">{t("tax.situation", { year: report.year - 1 })}</th>
                      <th className="num">{t("tax.situation", { year: report.year })}</th>
                    </tr>
                  </thead>
                  <tbody>
                    {report.debts.map((d) => (
                      <tr key={`${d.account}-${d.symbol}`}>
                        <td>{d.account}</td>
                        <td>
                          <strong>{d.symbol}</strong>{" "}
                          <span className="muted small">{f.crypto(d.quantity)}</span>
                        </td>
                        <td className="num">{d.valuePrev === null ? "—" : brl(d.valuePrev)}</td>
                        <td className="num">{d.value === null ? "—" : brl(d.value)}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </section>
            )}

            {report.income.length > 0 && (
              <section className="card" aria-label={t("tax.incomeTitle")}>
                <h3 className="card-title">{t("tax.incomeTitle")}</h3>
                <p className="muted small">{t("tax.incomeHint")}</p>
                <table className="mini">
                  <thead>
                    <tr>
                      <th>{t("tax.date")}</th>
                      <th>{t("tax.account")}</th>
                      <th className="num">{t("tax.quantity")}</th>
                      <th className="num">{t("tax.value")}</th>
                    </tr>
                  </thead>
                  <tbody>
                    {report.income.map((i, n) => (
                      <tr key={n}>
                        <td>{f.date(i.date, false)}</td>
                        <td>{i.account}</td>
                        <td className="num">
                          {f.crypto(i.quantity)} {i.symbol}
                        </td>
                        <td className="num">{brl(i.value)}</td>
                      </tr>
                    ))}
                  </tbody>
                  <tfoot>
                    <tr>
                      <td colSpan={3}>{t("tax.incomeTotal")}</td>
                      <td className="num">
                        <strong>{brl(report.incomeTotal)}</strong>
                      </td>
                    </tr>
                  </tfoot>
                </table>
              </section>
            )}

            {(state?.defiAccounts.length ?? 0) > 0 && <p className="callout">{t("tax.aaveNote")}</p>}
          </>
        )
      )}
    </div>
  );
}
