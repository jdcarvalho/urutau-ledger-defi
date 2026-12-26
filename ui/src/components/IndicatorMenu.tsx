import { useCallback, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  INDICATORS,
  INDICATOR_IDS,
  defaultParams,
  searchIndicators,
  validParams,
  type IndicatorId,
  type IndicatorSetting,
  type IndicatorSettings,
} from "../lib/indicators";
import { Modal } from "./Modal";

/** Button and window to find, add, configure and remove the chart's indicators. */
export function IndicatorMenu({
  value,
  hasVolume,
  onChange,
  onProperties,
}: {
  value: IndicatorSettings;
  hasVolume: boolean;
  onChange: (changes: Partial<Record<IndicatorId, IndicatorSetting>>) => void;
  onProperties: (id: IndicatorId) => void;
}) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const close = useCallback(() => setOpen(false), []);
  const name = (id: IndicatorId) => t(`asset.indicator.${id}`);
  const active = INDICATOR_IDS.filter((id) => value[id].on);
  const found = searchIndicators(query, name);
  const set = (id: IndicatorId, s: Partial<IndicatorSetting>) => onChange({ [id]: { ...value[id], ...s } });
  const unavailable = (id: IndicatorId) => !hasVolume && INDICATORS[id].needsVolume === true;

  return (
    <>
      <button
        className="btn small"
        aria-haspopup="dialog"
        onClick={() => {
          setQuery("");
          setOpen(true);
        }}
      >
        {t("asset.indicators")}
        {active.length > 0 && ` (${active.length})`}
      </button>
      {open && (
        <Modal title={t("asset.indicators")} onClose={close}>
          <input
            className="input"
            type="search"
            placeholder={t("asset.indicatorSearch")}
            aria-label={t("asset.indicatorSearch")}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
          <ul className="indicator-list" aria-label={t("asset.indicatorAdd")}>
            {found.map((id) => (
              <li key={id}>
                <button
                  disabled={value[id].on || unavailable(id)}
                  title={unavailable(id) ? t("asset.indicatorNoVolume") : undefined}
                  onClick={() => set(id, { on: true })}
                >
                  <span>{name(id)}</span>
                  <span className="muted small">
                    {value[id].on
                      ? t("asset.indicatorAdded")
                      : t(INDICATORS[id].overlay ? "asset.indicatorsOver" : "asset.indicatorsBelow")}
                  </span>
                </button>
              </li>
            ))}
          </ul>
          {found.length === 0 && <p className="muted small">{t("asset.indicatorNone")}</p>}
          {active.length > 0 && (
            <section aria-label={t("asset.indicatorsActive")} className="indicator-active">
              <header>
                <h3 className="card-title">{t("asset.indicatorsActive")}</h3>
                {active.length > 1 && (
                  <button
                    className="link small"
                    onClick={() =>
                      onChange(Object.fromEntries(active.map((id) => [id, { ...value[id], on: false }])))
                    }
                  >
                    {t("asset.indicatorRemoveAll")}
                  </button>
                )}
              </header>
              {active.map((id) => (
                <div key={id} className="indicator-row">
                  <span title={unavailable(id) ? t("asset.indicatorNoVolume") : undefined}>
                    {name(id)}
                    {unavailable(id) && " ⚠"}
                  </span>
                  {INDICATORS[id].params.length > 0 && (
                    <ParamInputs
                      id={id}
                      params={value[id].params}
                      onChange={(params) => set(id, { params })}
                    />
                  )}
                  <button
                    className="icon-btn"
                    aria-label={`${t("asset.properties")}: ${name(id)}`}
                    title={t("asset.properties")}
                    onClick={() => {
                      close();
                      onProperties(id);
                    }}
                  >
                    ⚙
                  </button>
                  <button
                    className="icon-btn"
                    aria-label={t("asset.indicatorRemove", { name: name(id) })}
                    title={t("asset.indicatorRemove", { name: name(id) })}
                    onClick={() => set(id, { on: false })}
                  >
                    ✕
                  </button>
                </div>
              ))}
            </section>
          )}
        </Modal>
      )}
    </>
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
