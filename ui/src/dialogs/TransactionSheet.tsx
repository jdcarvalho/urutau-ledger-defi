import { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { api } from "../api";
import type { Asset } from "../bindings/Asset";
import type { BuySimulation } from "../bindings/BuySimulation";
import type { CatalogCoin } from "../bindings/CatalogCoin";
import type { FundingSource } from "../bindings/FundingSource";
import type { TxType } from "../bindings/TxType";
import { AssetLogo } from "../components/AssetLogo";
import { Modal } from "../components/Modal";
import { errorText } from "../errors";
import * as D from "../lib/decimal";
import { convertText, fromBtc, isBtc, loadUnit, saveUnit, toBtc, type BtcUnit } from "../lib/sats";
import { useApp, useFmt, type TxSheetOptions } from "../store";
import { SwapSheet } from "./SwapSheet";

type Tab = "buy" | "sell" | "transfer" | "swap";
type Choice =
  | { mode: "existing"; asset: Asset }
  | { mode: "catalog"; coin: CatalogCoin }
  | { mode: "manual" }
  | { mode: "fiat" }
  | null;

const FIATS = ["BRL", "USD", "EUR"];

function toLocalInput(iso?: string): string {
  const d = iso ? new Date(iso) : new Date();
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}T${p(d.getHours())}:${p(d.getMinutes())}`;
}

function useDebounced<T>(value: T, ms: number): T {
  const [v, setV] = useState(value);
  useEffect(() => {
    const id = setTimeout(() => setV(value), ms);
    return () => clearTimeout(id);
  }, [value, ms]);
  return v;
}

export function TransactionSheet({ opts }: { opts: TxSheetOptions }) {
  const { t } = useTranslation();
  const { state, closeDialog, toast, reload, base } = useApp();
  const f = useFmt();
  const edit = opts.edit;
  const wallets = (state?.wallets ?? []).filter((w) => !w.archived);
  const allAssets = useMemo(() => state?.assets ?? [], [state]);
  const editAsset = edit ? allAssets.find((a) => a.id === edit.assetId) : undefined;
  const presetAsset = opts.assetId ? allAssets.find((a) => a.id === opts.assetId) : editAsset;

  const [tab, setTab] = useState<Tab>(edit ? (edit.type === "sell" ? "sell" : "buy") : (opts.tab ?? "buy"));
  const [walletId, setWalletId] = useState(presetAsset?.walletId ?? opts.walletId ?? wallets[0]?.id ?? "");
  const [choice, setChoice] = useState<Choice>(presetAsset ? { mode: "existing", asset: presetAsset } : null);
  const [quick, setQuick] = useState(opts.quick ?? false);
  const [query, setQuery] = useState("");
  const [results, setResults] = useState<CatalogCoin[]>([]);
  const [manualSymbol, setManualSymbol] = useState("");
  const [manualName, setManualName] = useState("");
  const [manualPrice, setManualPrice] = useState("");
  const [fiat, setFiat] = useState(base);
  const [date, setDate] = useState(toLocalInput(edit?.date));
  const [btcUnit, setBtcUnit] = useState<BtcUnit>(loadUnit);
  const [qty, setQty] = useState(() => {
    if (!edit) return "";
    const q = edit.quantity.replace(/^-/, "");
    return editAsset && isBtc(editAsset.symbol, editAsset.coinId) ? fromBtc(q, btcUnit) : q;
  });
  const [priceMode, setPriceMode] = useState<"unit" | "total">("unit");
  const [price, setPrice] = useState(edit?.unitPrice ?? "");
  const [priceCurrency, setPriceCurrency] = useState(edit?.priceCurrency ?? base);
  const [fee, setFee] = useState(edit && edit.fee !== "0" ? edit.fee : "");
  const [feeCurrency, setFeeCurrency] = useState(edit?.feeCurrency ?? "");
  const [funding, setFunding] = useState<FundingSource>(edit?.fundingSource ?? "own");
  const [note, setNote] = useState(edit?.note ?? "");
  const [toWallet, setToWallet] = useState(wallets.find((w) => w.id !== walletId)?.id ?? "");
  const [sim, setSim] = useState<BuySimulation | null>(null);
  const [available, setAvailable] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const walletAssets = allAssets.filter((a) => a.walletId === walletId);
  const existing = choice?.mode === "existing" ? choice.asset : null;
  const isFiat = choice?.mode === "fiat" || existing?.kind === "fiat";
  const symbol =
    choice?.mode === "existing"
      ? choice.asset.symbol
      : choice?.mode === "catalog"
        ? choice.coin.symbol.toUpperCase()
        : choice?.mode === "manual"
          ? manualSymbol.toUpperCase()
          : choice?.mode === "fiat"
            ? fiat
            : "";

  // Bitcoin quantities can be typed in BTC or sats; everything below works in BTC.
  const btc =
    !isFiat &&
    isBtc(
      symbol,
      choice?.mode === "catalog" ? choice.coin.id : choice?.mode === "existing" ? choice.asset.coinId : null,
    );
  const qtyUnit: BtcUnit = btc ? btcUnit : "btc";
  // A transfer's fee is paid in the asset itself, so it follows the same unit.
  const feeUnit: BtcUnit = tab === "transfer" ? qtyUnit : "btc";
  const qtyParsed = D.parseInput(qty);
  const qtyDec = qtyParsed && toBtc(qtyParsed, qtyUnit);
  const priceDec = price.trim() ? D.parseInput(price) : null;
  const feeParsed = fee.trim() ? D.parseInput(fee) : "0";
  const feeDec = feeParsed && toBtc(feeParsed, feeUnit);
  const decimalSep = (1.5).toLocaleString(f.locale).charAt(1);
  const switchUnit = (next: BtcUnit) => {
    if (next === btcUnit) return;
    setQty((q) => convertText(q, btcUnit, next, decimalSep));
    if (tab === "transfer") setFee((v) => convertText(v, btcUnit, next, decimalSep));
    setBtcUnit(next);
    saveUnit(next);
  };
  const unitLabel = (u: BtcUnit) => (u === "sats" ? "sats" : symbol);
  const unitPrice =
    priceDec && priceMode === "total" && qtyDec && D.sign(qtyDec) > 0 ? D.div(priceDec, qtyDec) : priceDec;
  const badQty = qty.trim() !== "" && (qtyDec === null || D.sign(qtyDec) <= 0);
  const badPrice = price.trim() !== "" && priceDec === null;
  const badFee = fee.trim() !== "" && feeDec === null;
  const exceeds =
    (tab === "sell" || tab === "transfer") && available && qtyDec ? D.cmp(qtyDec, available) > 0 : false;

  // Catalog autocomplete.
  const dq = useDebounced(query, 200);
  useEffect(() => {
    if (choice) return;
    let alive = true;
    api
      .searchCatalog(dq)
      .then((r) => alive && setResults(r))
      .catch(() => alive && setResults([]));
    return () => {
      alive = false;
    };
  }, [dq, choice]);

  // Available quantity for sells and transfers.
  useEffect(() => {
    if (!existing || tab === "buy") {
      setAvailable(null);
      return;
    }
    let alive = true;
    api
      .getPosition(existing.id)
      .then((p) => alive && setAvailable(p.quantity))
      .catch(() => alive && setAvailable(null));
    return () => {
      alive = false;
    };
  }, [existing, tab]);

  // Picking a coin fetches its quote right away, so a new coin has a market price before saving.
  const pickedCoin =
    choice?.mode === "catalog"
      ? { id: choice.coin.id, symbol: choice.coin.symbol }
      : choice?.mode === "existing" && choice.asset.coinId
        ? { id: choice.asset.coinId, symbol: choice.asset.symbol }
        : null;
  const [quoteTick, setQuoteTick] = useState(0);
  const [quoteState, setQuoteState] = useState<"idle" | "loading" | "error">("idle");
  useEffect(() => {
    if (!pickedCoin) {
      setQuoteState("idle");
      return;
    }
    let alive = true;
    setQuoteState("loading");
    api
      .fetchQuote(pickedCoin.id, pickedCoin.symbol)
      .then(() => {
        if (!alive) return;
        setQuoteState("idle");
        setQuoteTick((n) => n + 1);
      })
      .catch(() => alive && setQuoteState("error"));
    return () => {
      alive = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [pickedCoin?.id]);

  // Live average-cost simulation (buy).
  const simKey = useDebounced(
    JSON.stringify({
      tab,
      a: existing?.id,
      c: choice?.mode === "catalog" ? choice.coin.id : null,
      qtyDec,
      unitPrice,
      feeDec,
      priceCurrency,
      quick,
      quoteTick,
    }),
    300,
  );
  useEffect(() => {
    const k = JSON.parse(simKey) as {
      tab: Tab;
      a?: string;
      c: string | null;
      qtyDec: string | null;
      unitPrice: string | null;
      feeDec: string | null;
      priceCurrency: string;
      quick: boolean;
    };
    if (k.tab !== "buy" || !k.qtyDec || D.sign(k.qtyDec) <= 0 || isFiat || (!k.a && !k.c)) {
      setSim(null);
      return;
    }
    let alive = true;
    api
      .simulateBuy({
        assetId: k.a ?? null,
        coinId: k.c,
        quantity: k.qtyDec,
        unitPrice: k.quick ? null : k.unitPrice,
        fee: k.quick ? "0" : (k.feeDec ?? "0"),
        currency: k.priceCurrency,
      })
      .then((s) => alive && setSim(s))
      .catch(() => alive && setSim(null));
    return () => {
      alive = false;
    };
  }, [simKey, isFiat]);

  const canSave =
    !!walletId &&
    !!choice &&
    !!qtyDec &&
    D.sign(qtyDec) > 0 &&
    !badPrice &&
    !badFee &&
    !exceeds &&
    (tab !== "transfer" || (!!toWallet && toWallet !== walletId && !!existing)) &&
    (choice.mode !== "manual" || (!!manualSymbol.trim() && !!manualName.trim()));

  const resolveAsset = async (): Promise<Asset> => {
    if (!choice) throw new Error("no asset");
    if (choice.mode === "existing") return choice.asset;
    if (choice.mode === "catalog") {
      const found = walletAssets.find((a) => a.coinId === choice.coin.id);
      if (found) return found;
      return api.addAsset({
        walletId,
        kind: "crypto",
        coinId: choice.coin.id,
        symbol: choice.coin.symbol.toUpperCase(),
        name: choice.coin.name,
        image: choice.coin.image,
        manualPrice: null,
        manualPriceCurrency: null,
      });
    }
    if (choice.mode === "fiat") {
      const found = walletAssets.find((a) => a.kind === "fiat" && a.symbol === fiat);
      if (found) return found;
      return api.addAsset({
        walletId,
        kind: "fiat",
        coinId: null,
        symbol: fiat,
        name: fiat,
        image: null,
        manualPrice: null,
        manualPriceCurrency: null,
      });
    }
    return api.addAsset({
      walletId,
      kind: "manual",
      coinId: null,
      symbol: manualSymbol.trim().toUpperCase(),
      name: manualName.trim(),
      image: null,
      manualPrice: D.parseInput(manualPrice),
      manualPriceCurrency: base,
    });
  };

  const save = async () => {
    if (!canSave || !qtyDec) return;
    setBusy(true);
    setError(null);
    try {
      const asset = await resolveAsset();
      const iso = new Date(date).toISOString();
      if (tab === "transfer") {
        await api.transfer({
          fromAssetId: asset.id,
          toWalletId: toWallet,
          quantity: qtyDec,
          fee: feeDec ?? "0",
          date: iso,
          note: note.trim() || null,
        });
      } else {
        const type: TxType =
          edit && edit.type !== "buy" && edit.type !== "sell" ? edit.type : tab === "sell" ? "sell" : "buy";
        const fiatPrice = isFiat ? "1" : null;
        await api.saveTransaction({
          id: edit?.id ?? null,
          priceSource: edit?.priceSource ?? null,
          assetId: asset.id,
          type,
          quantity: edit?.type === "adjustment" && edit.quantity.startsWith("-") ? D.neg(qtyDec) : qtyDec,
          unitPrice: fiatPrice ?? (quick ? null : priceMode === "unit" ? priceDec : null),
          totalPaid: fiatPrice || quick || priceMode === "unit" ? null : priceDec,
          priceCurrency: isFiat ? asset.symbol : priceCurrency,
          fee: quick ? "0" : (feeDec ?? "0"),
          feeCurrency: quick || !fee.trim() ? null : feeCurrency || priceCurrency,
          fundingSource: funding,
          borrowRoundId: edit?.borrowRoundId ?? null,
          date: iso,
          note: note.trim() || null,
        });
      }
      toast(tab === "transfer" ? t("tx.transferred") : t("tx.saved"), "success");
      await reload();
      closeDialog();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  const currencies = Array.from(new Set([base, "BRL", "USD", "USDT"]));

  const tabsBar = !edit && (
    <div className="tabs" role="tablist">
      {(["buy", "sell", "transfer", "swap"] as Tab[]).map((k) => (
        <button
          key={k}
          role="tab"
          aria-selected={tab === k}
          className={`tab ${tab === k ? "on" : ""}`}
          onClick={() => setTab(k)}
        >
          {t(`tx.${k}`)}
        </button>
      ))}
      {tab === "buy" && (
        <label className="check push-right" title={t("tx.quickHint")}>
          <input type="checkbox" checked={quick} onChange={(e) => setQuick(e.target.checked)} />
          {t("tx.quick")}
        </label>
      )}
    </div>
  );

  if (tab === "swap" && !edit) return <SwapSheet opts={opts} tabs={tabsBar} />;

  return (
    <Modal
      variant="sheet"
      wide
      title={edit ? t("tx.editTitle") : t("tx.title")}
      onClose={closeDialog}
      footer={
        <>
          {error && (
            <span className="error-text" role="alert">
              {error}
            </span>
          )}
          <span className="grow" />
          <button className="btn" onClick={closeDialog}>
            {t("common.cancel")}
          </button>
          <button className="btn primary" disabled={!canSave || busy} onClick={() => void save()}>
            {busy ? t("common.saving") : t("common.save")}
          </button>
        </>
      }
    >
      {tabsBar}
      {edit && <p className="muted">{t(`tx.types.${edit.type}`)}</p>}

      <form
        className="form"
        onSubmit={(e) => {
          e.preventDefault();
          void save();
        }}
      >
        <div className="field-row">
          <label className="field">
            <span>{t("tx.wallet")}</span>
            <select
              className="input"
              value={walletId}
              disabled={!!edit || !!opts.assetId}
              onChange={(e) => {
                setWalletId(e.target.value);
                setChoice(null);
              }}
            >
              {wallets.map((w) => (
                <option key={w.id} value={w.id}>
                  {w.name}
                </option>
              ))}
            </select>
          </label>
          {tab === "transfer" && (
            <label className="field">
              <span>{t("tx.toWallet")}</span>
              <select className="input" value={toWallet} onChange={(e) => setToWallet(e.target.value)}>
                {wallets
                  .filter((w) => w.id !== walletId)
                  .map((w) => (
                    <option key={w.id} value={w.id}>
                      {w.name}
                    </option>
                  ))}
              </select>
            </label>
          )}
        </div>

        <fieldset className="field">
          <legend>{t("tx.asset")}</legend>
          {choice ? (
            <div className="chosen">
              {choice.mode === "manual" ? (
                <div className="field-row">
                  <input
                    className="input"
                    placeholder={t("tx.symbol")}
                    value={manualSymbol}
                    onChange={(e) => setManualSymbol(e.target.value)}
                    aria-label={t("tx.symbol")}
                  />
                  <input
                    className="input"
                    placeholder={t("tx.name")}
                    value={manualName}
                    onChange={(e) => setManualName(e.target.value)}
                    aria-label={t("tx.name")}
                  />
                  <input
                    className="input num"
                    placeholder={t("tx.manualPrice")}
                    value={manualPrice}
                    onChange={(e) => setManualPrice(e.target.value)}
                    aria-label={t("tx.manualPrice")}
                    inputMode="decimal"
                  />
                </div>
              ) : choice.mode === "fiat" ? (
                <select
                  className="input"
                  value={fiat}
                  onChange={(e) => setFiat(e.target.value)}
                  aria-label={t("tx.fiatCurrency")}
                >
                  {Array.from(new Set([base, ...FIATS])).map((c) => (
                    <option key={c}>{c}</option>
                  ))}
                </select>
              ) : (
                <span className="asset-cell">
                  <AssetLogo
                    symbol={symbol}
                    image={choice.mode === "catalog" ? choice.coin.image : choice.asset.image}
                  />
                  <strong>{symbol}</strong>
                  <span className="muted">
                    {choice.mode === "catalog" ? choice.coin.name : choice.asset.name}
                  </span>
                </span>
              )}
              {!edit && !opts.assetId && (
                <button type="button" className="link" onClick={() => setChoice(null)}>
                  {t("tx.change")}
                </button>
              )}
            </div>
          ) : (
            <div className="picker">
              {walletAssets.length > 0 && (
                <div className="chips" aria-label={t("tx.existing")}>
                  {walletAssets.map((a) => (
                    <button
                      type="button"
                      key={a.id}
                      className="chip"
                      onClick={() => setChoice({ mode: "existing", asset: a })}
                    >
                      <AssetLogo symbol={a.symbol} image={a.image} size={16} /> {a.symbol}
                    </button>
                  ))}
                </div>
              )}
              {tab === "buy" && (
                <>
                  <input
                    className="input"
                    type="search"
                    placeholder={t("tx.searchAsset")}
                    aria-label={t("tx.searchAsset")}
                    value={query}
                    onChange={(e) => setQuery(e.target.value)}
                  />
                  <ul className="results" role="listbox">
                    {results.map((c) => (
                      <li key={c.id}>
                        <button
                          type="button"
                          role="option"
                          aria-selected="false"
                          className="result"
                          onClick={() => setChoice({ mode: "catalog", coin: c })}
                        >
                          <AssetLogo symbol={c.symbol} image={c.image} size={18} />
                          <strong>{c.symbol.toUpperCase()}</strong>
                          <span className="muted">{c.name}</span>
                          {c.rank && <span className="muted push-right">#{c.rank}</span>}
                        </button>
                      </li>
                    ))}
                  </ul>
                  <div className="row-actions">
                    <button type="button" className="link" onClick={() => setChoice({ mode: "manual" })}>
                      + {t("tx.manualAsset")}
                    </button>
                    <button type="button" className="link" onClick={() => setChoice({ mode: "fiat" })}>
                      + {t("tx.fiatCash")}
                    </button>
                  </div>
                </>
              )}
              {tab !== "buy" && walletAssets.length === 0 && <p className="muted">{t("tx.selectAsset")}</p>}
            </div>
          )}
        </fieldset>

        <div className="field-row">
          <div className="field">
            <label htmlFor="tx-qty">{t("tx.quantity")}</label>
            <div className={btc ? "input-addon" : undefined}>
              <input
                id="tx-qty"
                className="input num"
                inputMode="decimal"
                value={qty}
                onChange={(e) => setQty(e.target.value)}
                aria-invalid={badQty || exceeds}
                required
              />
              {btc && (
                <div className="seg small" role="radiogroup" aria-label={t("tx.qtyUnit")}>
                  {(["btc", "sats"] as BtcUnit[]).map((u) => (
                    <button
                      type="button"
                      key={u}
                      role="radio"
                      aria-checked={btcUnit === u}
                      className={btcUnit === u ? "on" : ""}
                      onClick={() => switchUnit(u)}
                    >
                      {unitLabel(u)}
                    </button>
                  ))}
                </div>
              )}
            </div>
            {available !== null && (
              <small className={exceeds ? "error-text" : "muted"}>
                {t("tx.available", { qty: f.unit(fromBtc(available, qtyUnit), unitLabel(qtyUnit)) })}
              </small>
            )}
          </div>
          {!quick && (
            <label className="field">
              <span>{t("tx.date")}</span>
              <input
                className="input"
                type="datetime-local"
                value={date}
                max={toLocalInput()}
                onChange={(e) => setDate(e.target.value)}
              />
            </label>
          )}
        </div>

        {tab !== "transfer" && !quick && !isFiat && (
          <div className="field-row with-seg">
            <div className="field">
              <div className="seg" role="radiogroup" aria-label={t("tx.unitPrice")}>
                <button
                  type="button"
                  role="radio"
                  aria-checked={priceMode === "unit"}
                  className={priceMode === "unit" ? "on" : ""}
                  onClick={() => setPriceMode("unit")}
                >
                  {t("tx.unitPrice")}
                </button>
                <button
                  type="button"
                  role="radio"
                  aria-checked={priceMode === "total"}
                  className={priceMode === "total" ? "on" : ""}
                  onClick={() => setPriceMode("total")}
                >
                  {tab === "sell" ? t("tx.totalReceived") : t("tx.totalPaid")}
                </button>
              </div>
              <input
                className="input num"
                inputMode="decimal"
                value={price}
                onChange={(e) => setPrice(e.target.value)}
                aria-invalid={badPrice}
                aria-label={priceMode === "unit" ? t("tx.unitPrice") : t("tx.totalPaid")}
                placeholder={t("common.optional")}
              />
              {!price.trim() && <small className="muted">{t("tx.priceBlank")}</small>}
              {edit?.priceSource === "market_estimate" && (
                <span className="badge est">{t("table.estimated")}</span>
              )}
            </div>
            <label className="field narrow">
              <span>{t("tx.priceCurrency")}</span>
              <select
                className="input"
                value={priceCurrency}
                onChange={(e) => setPriceCurrency(e.target.value)}
              >
                {currencies.map((c) => (
                  <option key={c}>{c}</option>
                ))}
              </select>
            </label>
          </div>
        )}

        {!quick && (
          <div className="field-row">
            <label className="field">
              <span>
                {t("tx.fee")}
                {tab === "transfer" && symbol && ` (${unitLabel(feeUnit)})`}{" "}
                <em className="muted">({t("common.optional")})</em>
              </span>
              <input
                className="input num"
                inputMode="decimal"
                value={fee}
                onChange={(e) => setFee(e.target.value)}
                aria-invalid={badFee}
              />
            </label>
            {tab !== "transfer" && (
              <label className="field narrow">
                <span>{t("tx.feeCurrency")}</span>
                <select
                  className="input"
                  value={feeCurrency || priceCurrency}
                  onChange={(e) => setFeeCurrency(e.target.value)}
                >
                  {Array.from(new Set([priceCurrency, base, ...(symbol ? [symbol] : [])])).map((c) => (
                    <option key={c}>{c}</option>
                  ))}
                </select>
              </label>
            )}
          </div>
        )}

        {tab === "buy" && (
          <fieldset className="field">
            <legend>{t("tx.funding")}</legend>
            <div className="seg" role="radiogroup">
              {(["own", "leverage"] as FundingSource[]).map((k) => (
                <button
                  type="button"
                  key={k}
                  role="radio"
                  aria-checked={funding === k}
                  className={funding === k ? "on" : ""}
                  onClick={() => setFunding(k)}
                >
                  {t(`tx.${k}`)}
                </button>
              ))}
            </div>
          </fieldset>
        )}

        {!quick && (
          <label className="field">
            <span>
              {t("tx.note")} <em className="muted">({t("common.optional")})</em>
            </span>
            <input className="input" value={note} onChange={(e) => setNote(e.target.value)} />
          </label>
        )}

        {tab === "buy" && sim && (
          <div className="sim-panel" aria-live="polite">
            <div>
              <span className="muted">{t("tx.currentAvg")}</span>{" "}
              <strong className="num">
                {f.privacy ? "••••" : f.price(sim.currentAvgCost, priceCurrency)}
              </strong>
              {" → "}
              <span className="muted">{t("tx.afterBuy")}</span>{" "}
              <strong className="num">{f.privacy ? "••••" : f.price(sim.newAvgCost, priceCurrency)}</strong>
            </div>
            {sim.estimated && (
              <small className="muted">
                <span className="badge est">{t("table.estimated")}</span>{" "}
                {t("tx.simEstimated", { price: f.price(sim.unitPrice, priceCurrency) })}
              </small>
            )}
          </div>
        )}
        {tab === "buy" && !sim && qtyDec && !priceDec && choice && !isFiat && (
          <p className="muted">
            {quoteState === "loading"
              ? t("tx.fetchingQuote")
              : quoteState === "error"
                ? t("tx.quoteFailed")
                : t("tx.simNoPrice")}
          </p>
        )}
      </form>
    </Modal>
  );
}
