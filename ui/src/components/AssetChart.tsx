import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { api } from "../api";
import type { CandleInterval } from "../bindings/CandleInterval";
import type { CandleSeries } from "../bindings/CandleSeries";
import type { ChartDrawing } from "../bindings/ChartDrawing";
import type { DrawingTool } from "../bindings/DrawingTool";
import { errorText } from "../errors";
import { confirmAction } from "../files";
import { isDaily, loadChartPrefs, saveChartPrefs, type ChartPrefs } from "../lib/candles";
import { getCopied, pastePlace, setCopied, STEP, type Copied } from "../lib/clipboard";
import { newDrawingId } from "../lib/drawings";
import { INDICATORS, PANE_HEIGHT, activeIndicators } from "../lib/indicators";
import { useApp } from "../store";
import { CandleChart, type ChartHandle, type ChartItem } from "./CandleChart";
import { DrawingBar, DrawingEditor } from "./DrawingBar";
import { DrawingProperties, IndicatorProperties } from "./ChartProperties";
import { IndicatorMenu } from "./IndicatorMenu";
import { useDrawings } from "./useDrawings";
import { useIndicators } from "./useIndicators";

const INTERVALS: CandleInterval[] = ["15m", "1h", "4h", "12h", "1d", "1w", "1M"];
const HEIGHT = 420;
/** Full screen: what the bar and margins take from the window's height, and each pane. */
const FULL_CHROME = 90;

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
    // The indicators have their own place (useIndicators).
    saveChartPrefs({ ...next, indicators: loadChartPrefs().indicators });
  };

  const [chosen, setIndicators] = useIndicators();
  const hasVolume = series === null || series.candles.some((c) => c.volume !== null);
  const indicators = useMemo(() => activeIndicators(chosen, hasVolume), [chosen, hasVolume]);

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
    (s: CandleSeries, fresh: boolean) =>
      api.getCandles(coinId, symbol, s.interval, null, s.currency !== "USD", fresh),
    [coinId, symbol],
  );

  const { drawings, save, remove, undo, redo, canUndo, canRedo } = useDrawings(coinId);
  const [tool, setTool] = useState<DrawingTool | null>(null);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [hidden, setHidden] = useState(false);
  const selected = hidden ? undefined : drawings.find((d) => d.id === selectedId);
  const pick = (k: DrawingTool | null) => {
    setTool(k);
    setSelectedId(null);
    if (k) setHidden(false);
  };
  const drawn = (d: ChartDrawing | null) => {
    setTool(null);
    if (!d) return;
    save({ ...d, coinId });
    setSelectedId(d.id);
  };
  const edit = (d: ChartDrawing) => {
    save(d);
    if (d.color !== prefs.drawColor) change({ drawColor: d.color });
  };
  const [editing, setEditing] = useState<ChartItem | null>(null);
  const closeEditing = useCallback(() => setEditing(null), []);
  const edited = editing && "drawing" in editing ? drawings.find((d) => d.id === editing.drawing) : undefined;
  const editedIndicator = editing && "indicator" in editing ? editing.indicator : null;
  const clear = async () => {
    if (await confirmAction(t("asset.drawingClearConfirm", { count: drawings.length, symbol })))
      remove(drawings.map((d) => d.id));
  };

  const travel = useCallback((step: () => void) => {
    setSelectedId(null);
    setHidden(false);
    step();
  }, []);

  const chart = useRef<ChartHandle>(null);
  const [clip, setClip] = useState<Copied | null>(getCopied);
  const keep = useCallback((drawing: ChartDrawing) => {
    const shape = chart.current?.toSpots(drawing.points);
    if (!shape) return;
    setCopied({ drawing, shape });
    setClip({ drawing, shape });
  }, []);
  const paste = useCallback(() => {
    const area = chart.current?.area();
    if (!clip || !area) return;
    const { drawing, shape } = clip;
    // On its own coin it goes by the prices and dates, wherever the chart is now.
    const own = drawing.coinId === coinId ? chart.current?.toSpots(drawing.points) : null;
    const spots = pastePlace(
      own ?? shape,
      area,
      own ? Math.max(STEP, area.bar) : null,
      drawing.tool === "horizontal_line",
    );
    const points = chart.current?.toPoints(spots);
    if (!points) return;
    const copy = { ...drawing, id: newDrawingId(), coinId, points };
    save(copy);
    // The next one goes beside this one, not over it.
    keep(copy);
    setTool(null);
    setHidden(false);
    setSelectedId(copy.id);
  }, [clip, coinId, save, keep]);

  const [full, setFull] = useState(false);
  const [windowHeight, setWindowHeight] = useState(window.innerHeight);
  useEffect(() => {
    const onResize = () => setWindowHeight(window.innerHeight);
    window.addEventListener("resize", onResize);
    return () => window.removeEventListener("resize", onResize);
  }, []);
  const panes = indicators.filter((x) => !INDICATORS[x.id].overlay).length;
  const height = full ? Math.max(240, windowHeight - FULL_CHROME - panes * PANE_HEIGHT) : HEIGHT;

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const typing = e.target instanceof HTMLElement && e.target.closest("input, textarea, select");
      if (document.querySelector('[aria-modal="true"]')) return;
      if (e.key === "Escape") {
        if (tool) setTool(null);
        else if (selectedId) setSelectedId(null);
        else setFull(false);
      } else if ((e.key === "Delete" || e.key === "Backspace") && selected && !typing) {
        e.preventDefault();
        remove([selected.id]);
      } else if ((e.metaKey || e.ctrlKey) && !e.altKey && !typing) {
        // In a text field the shortcuts keep undoing what was typed.
        const key = e.key.toLowerCase();
        if (key === "c" && !e.shiftKey) {
          // Text selected on the page is what the user means to copy.
          if (!selected || window.getSelection()?.toString()) return;
          e.preventDefault();
          return keep(selected);
        }
        if (key === "v" && !e.shiftKey) {
          if (!clip) return;
          e.preventDefault();
          return paste();
        }
        const back = key === "z" && !e.shiftKey;
        if (!back && key !== "z" && !(key === "y" && e.ctrlKey)) return;
        e.preventDefault();
        // Halfway through a drawing, undoing gives it up.
        if (tool) {
          if (back) setTool(null);
        } else travel(back ? undo : redo);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [tool, selectedId, selected, remove, travel, undo, redo, clip, keep, paste]);

  const intervals = series?.intervals ?? INTERVALS;
  // While loading, the button clicked; then the interval the source really had.
  const active = loading || !series ? interval : series.interval;

  return (
    <section className={full ? "card chart-full" : "card"}>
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
        <div className="seg" role="radiogroup" aria-label={t("asset.chartScale")}>
          {(["linear", "log"] as const).map((k) => (
            <button
              key={k}
              role="radio"
              aria-checked={prefs.log === (k === "log")}
              className={prefs.log === (k === "log") ? "on" : ""}
              title={t(`asset.chartScaleHints.${k}`)}
              onClick={() => change({ log: k === "log" })}
            >
              {t(`asset.chartScales.${k}`)}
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
            className={chosen[id].on ? "chip on" : "chip"}
            aria-pressed={chosen[id].on}
            disabled={id === "VOL" && !hasVolume}
            title={id === "VOL" && !hasVolume ? t("asset.indicatorNoVolume") : undefined}
            onClick={() => setIndicators({ [id]: { ...chosen[id], on: !chosen[id].on } })}
          >
            {t(`asset.indicatorQuick.${id}`)}
          </button>
        ))}
        <IndicatorMenu
          value={chosen}
          hasVolume={hasVolume}
          onChange={setIndicators}
          onProperties={(indicator) => setEditing({ indicator })}
        />
        <span className="grow" />
        {series && (
          <span className="muted small">
            {series.source === "binance" ? `Binance · ${symbol}/USDT` : "CoinGecko"}
          </span>
        )}
      </div>
      {series && series.candles.length > 0 ? (
        <div className={loading ? "chart-wrap loading" : "chart-wrap"} aria-busy={loading}>
          <DrawingBar
            tool={tool}
            magnet={prefs.magnet}
            hidden={hidden}
            full={full}
            count={drawings.length}
            onTool={pick}
            onMagnet={() => change({ magnet: !prefs.magnet })}
            onHidden={() => setHidden((h) => !h)}
            onClear={() => void clear()}
            onUndo={canUndo ? () => travel(undo) : undefined}
            onRedo={canRedo ? () => travel(redo) : undefined}
            onPaste={clip ? paste : undefined}
            onFull={() => setFull((x) => !x)}
          />
          <div className="chart-area">
            {tool ? (
              <p className="draw-editor small">{t(`asset.drawingHints.${tool}`)}</p>
            ) : (
              selected && (
                <DrawingEditor
                  key={selected.id}
                  drawing={selected}
                  onChange={edit}
                  onCopy={() => keep(selected)}
                  onProperties={() => setEditing({ drawing: selected.id })}
                  onDelete={() => remove([selected.id])}
                />
              )
            )}
            <CandleChart
              ref={chart}
              series={series}
              type={type}
              log={prefs.log}
              theme={settings?.theme ?? ""}
              locale={locale}
              height={height}
              indicators={indicators}
              ariaLabel={`${symbol} ${t(`asset.interval.${series.interval}`)} ${series.currency}`}
              loadOlder={loadOlder}
              loadLatest={loadLatest}
              onRemoveIndicator={(id) => setIndicators({ [id]: { ...chosen[id], on: false } })}
              drawings={drawings}
              hideDrawings={hidden}
              selected={selected?.id ?? null}
              tool={tool}
              drawColor={prefs.drawColor}
              magnet={prefs.magnet}
              onDrawn={drawn}
              onMoved={save}
              onSelect={(id, on) => setSelectedId((now) => (on ? id : now === id ? null : now))}
              onEdit={setEditing}
            />
          </div>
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
      {edited && series && (
        <DrawingProperties
          key={edited.id}
          drawing={edited}
          currency={series.currency}
          rate={Number(series.rate) || 1}
          daily={isDaily(series.interval)}
          onSave={edit}
          onDelete={() => remove([edited.id])}
          onClose={closeEditing}
        />
      )}
      {editedIndicator && (
        <IndicatorProperties
          key={editedIndicator}
          id={editedIndicator}
          value={chosen[editedIndicator]}
          onSave={(s) => setIndicators({ [editedIndicator]: s })}
          onClose={closeEditing}
        />
      )}
    </section>
  );
}
