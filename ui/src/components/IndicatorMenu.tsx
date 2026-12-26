import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  INDICATORS,
  INDICATOR_IDS,
  defaultParams,
  validParams,
  type IndicatorId,
  type IndicatorSetting,
  type IndicatorSettings,
} from "../lib/indicators";

/** Width of `.indicator-menu` plus a margin, in px. */
const MENU_WIDTH = 460;

/** "Indicadores ▾": turns each indicator on or off and sets its periods. */
export function IndicatorMenu({
  value,
  hasVolume,
  onChange,
}: {
  value: IndicatorSettings;
  hasVolume: boolean;
  onChange: (id: IndicatorId, s: IndicatorSetting) => void;
}) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const [toLeft, setToLeft] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => {
      if (!ref.current?.contains(e.target as Node)) setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && setOpen(false);
    document.addEventListener("mousedown", onDown);
    window.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown);
      window.removeEventListener("keydown", onKey);
    };
  }, [open]);
  const count = INDICATOR_IDS.filter((id) => value[id].on).length;

  const group = (overlay: boolean) => (
    <fieldset>
      <legend>{t(overlay ? "asset.indicatorsOver" : "asset.indicatorsBelow")}</legend>
      {INDICATOR_IDS.filter((id) => INDICATORS[id].overlay === overlay).map((id) => {
        const unavailable = !hasVolume && INDICATORS[id].needsVolume === true;
        return (
          <div key={id} className="indicator-row">
            <label title={unavailable ? t("asset.indicatorNoVolume") : undefined}>
              <input
                type="checkbox"
                checked={value[id].on}
                disabled={unavailable}
                onChange={(e) => onChange(id, { ...value[id], on: e.target.checked })}
              />{" "}
              {t(`asset.indicator.${id}`)}
            </label>
            {value[id].on && !unavailable && INDICATORS[id].params.length > 0 && (
              <ParamInputs
                id={id}
                params={value[id].params}
                onChange={(params) => onChange(id, { on: true, params })}
              />
            )}
          </div>
        );
      })}
    </fieldset>
  );

  return (
    <div className="menu-wrap" ref={ref}>
      <button
        className="btn small"
        aria-haspopup="dialog"
        aria-expanded={open}
        onClick={(e) => {
          // Opens to the side where it fits.
          setToLeft(e.currentTarget.getBoundingClientRect().left + MENU_WIDTH > window.innerWidth);
          setOpen((o) => !o);
        }}
      >
        {t("asset.indicators")}
        {count > 0 && ` (${count})`} <span aria-hidden="true">▾</span>
      </button>
      {open && (
        <div
          className={toLeft ? "menu indicator-menu to-left" : "menu indicator-menu"}
          role="dialog"
          aria-label={t("asset.indicators")}
        >
          {group(true)}
          {group(false)}
        </div>
      )}
    </div>
  );
}

/** The texts typed are kept here; only a valid set of params reaches the chart. */
function ParamInputs({
  id,
  params,
  onChange,
}: {
  id: IndicatorId;
  params: (number | null)[];
  onChange: (params: (number | null)[]) => void;
}) {
  const { t } = useTranslation();
  const toText = (ps: (number | null)[]) => ps.map((p) => (p === null ? "" : String(p)));
  const [texts, setTexts] = useState(() => toText(params));
  const parse = (ts: string[]) => ts.map((x) => (x.trim() === "" ? null : Number(x)));
  const invalid = !validParams(id, parse(texts));
  const update = (next: string[]) => {
    setTexts(next);
    const parsed = parse(next);
    if (validParams(id, parsed)) onChange(parsed);
  };
  const isDefault = defaultParams(id).every((d, i) => params[i] === d) && !invalid;
  return (
    <div className="indicator-params">
      {INDICATORS[id].params.map((p, i) => {
        const label = t(`asset.indicatorParams.${p.label}`);
        return (
          <input
            key={i}
            type="number"
            className="input small"
            aria-label={`${id} ${label} ${i + 1}`}
            title={label}
            aria-invalid={invalid}
            min={p.min}
            max={p.max}
            step={p.decimal ? 0.1 : 1}
            value={texts[i]}
            onChange={(e) => update(texts.map((x, j) => (j === i ? e.target.value : x)))}
          />
        );
      })}
      {!isDefault && (
        <button
          className="icon-btn"
          title={t("asset.indicatorReset")}
          aria-label={t("asset.indicatorReset")}
          onClick={() => update(toText(defaultParams(id)))}
        >
          ↺
        </button>
      )}
    </div>
  );
}
