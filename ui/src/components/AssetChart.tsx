import { useCallback, useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { api } from "../api";
import type { CandleInterval } from "../bindings/CandleInterval";
import type { CandleSeries } from "../bindings/CandleSeries";
import { errorText } from "../errors";
import { loadChartPrefs, saveChartPrefs, type ChartPrefs } from "../lib/candles";
import { activeIndicators, type IndicatorId, type IndicatorSetting } from "../lib/indicators";
import { useApp } from "../store";
import { CandleChart } from "./CandleChart";
import { IndicatorMenu } from "./IndicatorMenu";

const INTERVALS: CandleInterval[] = ["15m", "1h", "4h", "1d", "1w"];

/** Price chart of a coin: candles or line, by interval, in USD or in the base currency. */
export function AssetChart({ coinId, symbol }: { coinId: string; symbol: string }) {
  const { t } = useTranslation();
  const { base, locale, settings } = useApp();
  const [prefs, setPrefs] = useState<ChartPrefs>(loadChartPrefs);
  const [series, setSeries] = useState<CandleSeries | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [retry, setRetry] = useState(0);
  const { interval, type } = prefs;
  const inBase = prefs.inBase && base !== "USD";

  const change = (p: Partial<ChartPrefs>) => {
    const next = { ...prefs, ...p };
    setPrefs(next);
    saveChartPrefs(next);
  };

  const setIndicator = (id: IndicatorId, s: IndicatorSetting) =>
    change({ indicators: { ...prefs.indicators, [id]: s } });
  const hasVolume = series === null || series.candles.some((c) => c.volume !== null);
  const indicators = useMemo(
    () => activeIndicators(prefs.indicators, hasVolume),
    [prefs.indicators, hasVolume],
  );

  useEffect(() => {
    let alive = true;
    // Keeps the previous series on screen while the new one loads.
    setLoading(true);
    setError(null);
    api
      .getCandles(coinId, symbol, interval, null, inBase)
      .then((s) => alive && setSeries(s))
      .catch((e) => {
        if (!alive) return;
        setError(errorText(e));
        setSeries(null);
      })
      .finally(() => alive && setLoading(false));
    return () => {
      alive = false;
    };
  }, [coinId, symbol, interval, inBase, base, retry]);

  const loadOlder = useCallback(
    (s: CandleSeries, before: string) =>
      api.getCandles(coinId, symbol, s.interval, before, s.currency !== "USD"),
    [coinId, symbol],
  );
  const loadLatest = useCallback(
    (s: CandleSeries) => api.getCandles(coinId, symbol, s.interval, null, s.currency !== "USD"),
    [coinId, symbol],
  );

  const intervals = series?.intervals ?? INTERVALS;
  // While loading, the button clicked; then the interval the source really had.
  const active = loading || !series ? interval : series.interval;

  return (
    <section className="card">
      <div className="chart-bar">
        <div className="seg" role="radiogroup" aria-label={t("asset.chartInterval")}>
          {intervals.map((i) => (
            <button
              key={i}
              role="radio"
              aria-checked={active === i}
              className={active === i ? "on" : ""}
              onClick={() => change({ interval: i })}
            >
              {t(`asset.interval.${i}`)}
            </button>
          ))}
        </div>
        <div className="seg" role="radiogroup" aria-label={t("asset.chartType")}>
          {(["candles", "line"] as const).map((k) => (
            <button
              key={k}
              role="radio"
              aria-checked={type === k}
              className={type === k ? "on" : ""}
              onClick={() => change({ type: k })}
            >
              {t(`asset.chartTypes.${k}`)}
            </button>
          ))}
        </div>
        {base !== "USD" && (
          <div className="seg" role="radiogroup" aria-label={t("asset.chartCurrency")}>
            {[false, true].map((b) => (
              <button
                key={String(b)}
                role="radio"
                aria-checked={inBase === b}
                className={inBase === b ? "on" : ""}
                title={b ? t("asset.chartBaseHint") : undefined}
                onClick={() => change({ inBase: b })}
              >
                {b ? base : "USD"}
              </button>
            ))}
          </div>
        )}
        {(["VOL", "MA"] as const).map((id) => (
          <button
            key={id}
            className={prefs.indicators[id].on ? "chip on" : "chip"}
            aria-pressed={prefs.indicators[id].on}
            disabled={id === "VOL" && !hasVolume}
            title={id === "VOL" && !hasVolume ? t("asset.indicatorNoVolume") : undefined}
            onClick={() => setIndicator(id, { ...prefs.indicators[id], on: !prefs.indicators[id].on })}
          >
            {t(`asset.indicatorQuick.${id}`)}
          </button>
        ))}
        <IndicatorMenu value={prefs.indicators} hasVolume={hasVolume} onChange={setIndicator} />
        <span className="grow" />
        {series && (
          <span className="muted small">
            {series.source === "binance" ? `Binance · ${symbol}/USDT` : "CoinGecko"}
          </span>
        )}
      </div>
      {series && series.candles.length > 1 ? (
        <div className={loading ? "chart-wrap loading" : "chart-wrap"} aria-busy={loading}>
          <CandleChart
            series={series}
            type={type}
            theme={settings?.theme ?? ""}
            locale={locale}
            height={380}
            indicators={indicators}
            ariaLabel={`${symbol} ${t(`asset.interval.${series.interval}`)} ${series.currency}`}
            loadOlder={loadOlder}
            loadLatest={loadLatest}
          />
        </div>
      ) : loading ? (
        <p className="muted pad">{t("common.loading")}</p>
      ) : (
        <p className="muted pad">
          {error ?? t("asset.noChart")}{" "}
          <button className="link" onClick={() => setRetry((n) => n + 1)}>
            {t("asset.retryChart")}
          </button>
        </p>
      )}
    </section>
  );
}
