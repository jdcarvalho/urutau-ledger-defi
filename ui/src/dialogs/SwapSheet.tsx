import { useEffect, useMemo, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { api } from "../api";
import type { Asset } from "../bindings/Asset";
import type { CatalogCoin } from "../bindings/CatalogCoin";
import type { PriceQuery } from "../bindings/PriceQuery";
import { AssetLogo } from "../components/AssetLogo";
import { Modal } from "../components/Modal";
import { errorText } from "../errors";
import * as D from "../lib/decimal";
import { useApp, useFmt, type TxSheetOptions } from "../store";

/** Destination of a swap: an asset already in the wallet, a catalog coin or fiat cash. */
type Target =
  | { mode: "existing"; asset: Asset }
  | { mode: "catalog"; coin: CatalogCoin }
  | { mode: "fiat"; code: string };

const FIATS = ["BRL", "USD", "EUR"];

function toLocalInput(iso?: string): string {
  const d = iso ? new Date(iso) : new Date();
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}T${p(d.getHours())}:${p(d.getMinutes())}`;
}

/** Decimal string → text for an input: rounded, without trailing zeros, with the locale separator. */
function toInput(v: string | null, dp: number, sep: string): string {
  if (!v) return "";
  let s = D.round(v, dp);
  if (s.includes(".")) s = s.replace(/0+$/, "").replace(/\.$/, "");
  return sep === "." ? s : s.replace(".", sep);
}

function useDebounced<T>(value: T, ms: number): T {
  const [v, setV] = useState(value);
  useEffect(() => {
    const id = setTimeout(() => setV(value), ms);
    return () => clearTimeout(id);
  }, [value, ms]);
  return v;
}

function targetSymbol(t: Target | null): string {
  if (!t) return "";
  if (t.mode === "existing") return t.asset.symbol;
  if (t.mode === "catalog") return t.coin.symbol.toUpperCase();
  return t.code;
}

/**
 * Swap between two assets, in the same wallet or another one. The conversion is suggested from
 * market prices (both editable), and the received amount can be adjusted. Saved as a sell of the
 * source and a buy of the destination for the same value, linked by a swap id.
 */
export function SwapSheet({ opts, tabs }: { opts: TxSheetOptions; tabs: ReactNode }) {
  const { t } = useTranslation();
  const { state, closeDialog, toast, reload, base } = useApp();
  const f = useFmt();
  const sep = (1.5).toLocaleString(f.locale).charAt(1);
  const wallets = (state?.wallets ?? []).filter((w) => !w.archived);
  const allAssets = useMemo(() => state?.assets ?? [], [state]);
  const preset = opts.assetId ? allAssets.find((a) => a.id === opts.assetId) : undefined;

  const [fromWallet, setFromWallet] = useState(preset?.walletId ?? opts.walletId ?? wallets[0]?.id ?? "");
  const [from, setFrom] = useState<Asset | null>(preset ?? null);
  const [toWallet, setToWallet] = useState(preset?.walletId ?? opts.walletId ?? wallets[0]?.id ?? "");
  const [target, setTarget] = useState<Target | null>(null);
  const [query, setQuery] = useState("");
  const [results, setResults] = useState<CatalogCoin[]>([]);
  const [qtyFrom, setQtyFrom] = useState("");
  const [qtyTo, setQtyTo] = useState("");
  const [qtyToTouched, setQtyToTouched] = useState(false);
  const [currency, setCurrency] = useState(base);
  const [priceFrom, setPriceFrom] = useState("");
  const [priceTo, setPriceTo] = useState("");
  const [priceFromTouched, setPriceFromTouched] = useState(false);
  const [priceToTouched, setPriceToTouched] = useState(false);
  const [quoting, setQuoting] = useState(false);
  const [date, setDate] = useState(toLocalInput());
  const [note, setNote] = useState("");
  const [available, setAvailable] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const fromAssets = allAssets.filter((a) => a.walletId === fromWallet);
  const toAssets = allAssets.filter((a) => a.walletId === toWallet && a.id !== from?.id);
  const toSymbol = targetSymbol(target);

  const qtyFromDec = D.parseInput(qtyFrom);
  const qtyToDec = D.parseInput(qtyTo);
  const priceFromDec = D.parseInput(priceFrom);
  const priceToDec = D.parseInput(priceTo);
  const exceeds = !!available && !!qtyFromDec && D.cmp(qtyFromDec, available) > 0;
  const value = qtyFromDec && priceFromDec ? D.mul(qtyFromDec, priceFromDec) : null;
  const suggested =
    value && priceToDec && D.sign(priceToDec) > 0 ? D.round(D.div(value, priceToDec) ?? "0", 8) : null;
  const rate = qtyFromDec && qtyToDec && D.sign(qtyFromDec) > 0 ? D.div(qtyToDec, qtyFromDec) : null;

  // Received amount follows the suggestion until the user types their own.
  useEffect(() => {
    if (!qtyToTouched) setQtyTo(toInput(suggested, 8, sep));
  }, [suggested, qtyToTouched, sep]);

  // Available balance of the source.
  useEffect(() => {
    if (!from) {
      setAvailable(null);
      return;
    }
    let alive = true;
    api
      .getPosition(from.id)
      .then((p) => alive && setAvailable(p.quantity))
      .catch(() => alive && setAvailable(null));
    return () => {
      alive = false;
    };
  }, [from]);

  // Catalog search for a destination that is not in the wallet yet.
  const dq = useDebounced(query, 200);
  useEffect(() => {
    if (target) return;
    let alive = true;
    api
      .searchCatalog(dq)
      .then((r) => alive && setResults(r))
      .catch(() => alive && setResults([]));
    return () => {
      alive = false;
    };
  }, [dq, target]);

  // Suggested prices (market quote at the chosen date); a price the user typed is kept.
  const iso = useMemo(() => {
    const d = new Date(date);
    return Number.isNaN(d.getTime()) ? new Date().toISOString() : d.toISOString();
  }, [date]);
  useEffect(() => {
    if (!from || priceFromTouched) return;
    let alive = true;
    const q: PriceQuery = { assetId: from.id, kind: null, coinId: null, symbol: null, currency, date: iso };
    api
      .priceQuote(q)
      .then((p) => alive && setPriceFrom(toInput(p, 8, sep)))
      .catch(() => alive && setPriceFrom(""));
    return () => {
      alive = false;
    };
  }, [from, currency, iso, priceFromTouched, sep]);
  useEffect(() => {
    if (!target || priceToTouched) return;
    let alive = true;
    const run = async () => {
      setQuoting(true);
      try {
        let q: PriceQuery;
        if (target.mode === "existing") {
          q = { assetId: target.asset.id, kind: null, coinId: null, symbol: null, currency, date: iso };
        } else if (target.mode === "catalog") {
          // A coin that is not in the portfolio yet needs its quote fetched first.
          await api.fetchQuote(target.coin.id, target.coin.symbol).catch(() => false);
          q = {
            assetId: null,
            kind: "crypto",
            coinId: target.coin.id,
            symbol: target.coin.symbol,
            currency,
            date: iso,
          };
        } else {
          q = { assetId: null, kind: "fiat", coinId: null, symbol: target.code, currency, date: iso };
        }
        const p = await api.priceQuote(q);
        if (alive) setPriceTo(toInput(p, 8, sep));
      } catch {
        if (alive) setPriceTo("");
      } finally {
        if (alive) setQuoting(false);
      }
    };
    void run();
    return () => {
      alive = false;
    };
  }, [target, currency, iso, priceToTouched, sep]);

  const canSave =
    !!from &&
    !!target &&
    !!qtyFromDec &&
    D.sign(qtyFromDec) > 0 &&
    !!qtyToDec &&
    D.sign(qtyToDec) > 0 &&
    !!priceFromDec &&
    D.sign(priceFromDec) > 0 &&
    !exceeds &&
    !(target.mode === "existing" && target.asset.id === from.id);

  const resolveTarget = async (): Promise<Asset> => {
    if (!target) throw new Error("no target");
    if (target.mode === "existing") return target.asset;
    const walletAssets = allAssets.filter((a) => a.walletId === toWallet);
    if (target.mode === "catalog") {
      const found = walletAssets.find((a) => a.coinId === target.coin.id);
      if (found) return found;
      return api.addAsset({
        walletId: toWallet,
        kind: "crypto",
        coinId: target.coin.id,
        symbol: target.coin.symbol.toUpperCase(),
        name: target.coin.name,
        image: target.coin.image,
        manualPrice: null,
        manualPriceCurrency: null,
      });
    }
    const found = walletAssets.find((a) => a.kind === "fiat" && a.symbol === target.code);
    if (found) return found;
    return api.addAsset({
      walletId: toWallet,
      kind: "fiat",
      coinId: null,
      symbol: target.code,
      name: target.code,
      image: null,
      manualPrice: null,
      manualPriceCurrency: null,
    });
  };

  const save = async () => {
    if (!canSave || !from || !qtyFromDec || !qtyToDec || !priceFromDec) return;
    setBusy(true);
    setError(null);
    try {
      const to = await resolveTarget();
      await api.swap({
        fromAssetId: from.id,
        toAssetId: to.id,
        fromQuantity: qtyFromDec,
        toQuantity: qtyToDec,
        unitPrice: priceFromDec,
        priceCurrency: currency,
        date: iso,
        note: note.trim() || null,
      });
      toast(t("tx.swapped"), "success");
      await reload();
      closeDialog();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  const currencies = Array.from(new Set([base, "BRL", "USD", "USDT"]));
  const walletSelect = (value: string, onChange: (v: string) => void, label: string) => (
    <label className="field">
      <span>{label}</span>
      <select className="input" value={value} onChange={(e) => onChange(e.target.value)}>
        {wallets.map((w) => (
          <option key={w.id} value={w.id}>
            {w.name}
          </option>
        ))}
      </select>
    </label>
  );

  return (
    <Modal
      variant="sheet"
      wide
      title={t("tx.title")}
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
      {tabs}
      <form
        className="form"
        onSubmit={(e) => {
          e.preventDefault();
          void save();
        }}
      >
        <fieldset className="field">
          <legend>{t("tx.swapFrom")}</legend>
          <div className="field-row">
            {walletSelect(
              fromWallet,
              (v) => {
                setFromWallet(v);
                setFrom(null);
                setPriceFromTouched(false);
              },
              t("tx.wallet"),
            )}
            <div className="field">
              <label htmlFor="swap-qty-from">{t("tx.swapQtyFrom")}</label>
              <input
                id="swap-qty-from"
                className="input num"
                inputMode="decimal"
                value={qtyFrom}
                onChange={(e) => setQtyFrom(e.target.value)}
                aria-invalid={(qtyFrom.trim() !== "" && !qtyFromDec) || exceeds}
              />
              {available !== null && from && (
                <small className={exceeds ? "error-text" : "muted"}>
                  {t("tx.available", { qty: f.unit(available, from.symbol) })}
                </small>
              )}
            </div>
          </div>
          {from ? (
            <div className="chosen">
              <span className="asset-cell">
                <AssetLogo symbol={from.symbol} image={from.image} />
                <strong>{from.symbol}</strong>
                <span className="muted">{from.name}</span>
              </span>
              <button
                type="button"
                className="link"
                onClick={() => {
                  setFrom(null);
                  setPriceFromTouched(false);
                }}
              >
                {t("tx.change")}
              </button>
            </div>
          ) : fromAssets.length > 0 ? (
            <div className="chips" aria-label={t("tx.existing")}>
              {fromAssets.map((a) => (
                <button type="button" key={a.id} className="chip" onClick={() => setFrom(a)}>
                  <AssetLogo symbol={a.symbol} image={a.image} size={16} /> {a.symbol}
                </button>
              ))}
            </div>
          ) : (
            <p className="muted">{t("tx.selectAsset")}</p>
          )}
        </fieldset>

        <fieldset className="field">
          <legend>{t("tx.swapTo")}</legend>
          <div className="field-row">
            {walletSelect(
              toWallet,
              (v) => {
                setToWallet(v);
                if (target?.mode === "existing") {
                  setTarget(null);
                  setPriceToTouched(false);
                }
              },
              t("tx.toWallet"),
            )}
            <div className="field">
              <label htmlFor="swap-qty-to">{t("tx.swapQtyTo")}</label>
              <input
                id="swap-qty-to"
                className="input num"
                inputMode="decimal"
                value={qtyTo}
                onChange={(e) => {
                  setQtyTo(e.target.value);
                  setQtyToTouched(true);
                }}
                aria-invalid={qtyTo.trim() !== "" && !qtyToDec}
              />
              {qtyToTouched && suggested && qtyToDec && D.cmp(D.round(qtyToDec, 8), suggested) !== 0 && (
                <small className="muted">
                  {t("tx.swapSuggested", { qty: f.unit(suggested, toSymbol) })}{" "}
                  <button type="button" className="link" onClick={() => setQtyToTouched(false)}>
                    {t("tx.swapUseSuggested")}
                  </button>
                </small>
              )}
            </div>
          </div>
          {target ? (
            <div className="chosen">
              {target.mode === "fiat" ? (
                <select
                  className="input"
                  value={target.code}
                  onChange={(e) => {
                    setTarget({ mode: "fiat", code: e.target.value });
                    setPriceToTouched(false);
                  }}
                  aria-label={t("tx.fiatCurrency")}
                >
                  {Array.from(new Set([base, ...FIATS])).map((c) => (
                    <option key={c}>{c}</option>
                  ))}
                </select>
              ) : (
                <span className="asset-cell">
                  <AssetLogo
                    symbol={toSymbol}
                    image={target.mode === "catalog" ? target.coin.image : target.asset.image}
                  />
                  <strong>{toSymbol}</strong>
                  <span className="muted">
                    {target.mode === "catalog" ? target.coin.name : target.asset.name}
                  </span>
                </span>
              )}
              <button
                type="button"
                className="link"
                onClick={() => {
                  setTarget(null);
                  setPriceToTouched(false);
                }}
              >
                {t("tx.change")}
              </button>
            </div>
          ) : (
            <div className="picker">
              {toAssets.length > 0 && (
                <div className="chips" aria-label={t("tx.existing")}>
                  {toAssets.map((a) => (
                    <button
                      type="button"
                      key={a.id}
                      className="chip"
                      onClick={() => setTarget({ mode: "existing", asset: a })}
                    >
                      <AssetLogo symbol={a.symbol} image={a.image} size={16} /> {a.symbol}
                    </button>
                  ))}
                </div>
              )}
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
                      onClick={() => setTarget({ mode: "catalog", coin: c })}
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
                <button
                  type="button"
                  className="link"
                  onClick={() => setTarget({ mode: "fiat", code: base })}
                >
                  + {t("tx.fiatCash")}
                </button>
              </div>
            </div>
          )}
        </fieldset>

        <div className="field-row">
          <label className="field">
            <span>{t("tx.swapPriceOf", { symbol: from?.symbol ?? "—" })}</span>
            <input
              className="input num"
              inputMode="decimal"
              value={priceFrom}
              onChange={(e) => {
                setPriceFrom(e.target.value);
                setPriceFromTouched(true);
              }}
              aria-invalid={priceFrom.trim() !== "" && !priceFromDec}
            />
          </label>
          <label className="field">
            <span>{t("tx.swapPriceOf", { symbol: toSymbol || "—" })}</span>
            <input
              className="input num"
              inputMode="decimal"
              value={priceTo}
              onChange={(e) => {
                setPriceTo(e.target.value);
                setPriceToTouched(true);
                setQtyToTouched(false);
              }}
              aria-invalid={priceTo.trim() !== "" && !priceToDec}
            />
          </label>
          <label className="field narrow">
            <span>{t("tx.swapCurrency")}</span>
            <select className="input" value={currency} onChange={(e) => setCurrency(e.target.value)}>
              {currencies.map((c) => (
                <option key={c}>{c}</option>
              ))}
            </select>
          </label>
        </div>

        <div className="field-row">
          <label className="field">
            <span>{t("tx.date")}</span>
            <input
              className="input"
              type="datetime-local"
              value={date}
              max={toLocalInput()}
              onChange={(e) => {
                setDate(e.target.value);
                setPriceFromTouched(false);
                setPriceToTouched(false);
              }}
            />
          </label>
          <label className="field">
            <span>
              {t("tx.note")} <em className="muted">({t("common.optional")})</em>
            </span>
            <input className="input" value={note} onChange={(e) => setNote(e.target.value)} />
          </label>
        </div>

        {from && target && (
          <div className="sim-panel" aria-live="polite">
            {rate && (
              <div>
                <strong className="num">
                  {t("tx.swapRate", { from: from.symbol, to: toSymbol, rate: f.crypto(rate) })}
                </strong>
              </div>
            )}
            {value && (
              <div className="muted">
                {t("tx.swapValue", { value: f.privacy ? "••••" : f.price(value, currency) })}
              </div>
            )}
            {!quoting && (!priceFromDec || !priceToDec) && (
              <small className="muted">{t("tx.swapNoPrice")}</small>
            )}
            {quoting && <small className="muted">{t("tx.fetchingQuote")}</small>}
            <small className="muted">{t("tx.swapHint", { from: from.symbol, to: toSymbol })}</small>
          </div>
        )}
      </form>
    </Modal>
  );
}
