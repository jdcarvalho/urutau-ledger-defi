import { useId, useState, type FormEvent, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import type { ChartDrawing } from "../bindings/ChartDrawing";
import type { LineDash } from "../bindings/LineDash";
import {
  DEFAULT_FILL,
  DRAWING_COLORS,
  LINE_DASHES,
  LINE_WIDTHS,
  PROJECTION,
  RETRACEMENT,
  fromDateField,
  toDateField,
} from "../lib/drawings";
import {
  INDICATORS,
  defaultParams,
  lineName,
  validParams,
  type IndicatorId,
  type IndicatorSetting,
} from "../lib/indicators";
import { useApp } from "../store";
import { cssVar } from "./EChart";
import { Modal } from "./Modal";

/** Window with the properties of something on the chart; nothing changes until it is saved. */
function PropertiesModal({
  title,
  invalid,
  removeLabel,
  onRemove,
  onSave,
  onClose,
  children,
}: {
  title: string;
  invalid: boolean;
  removeLabel: string;
  onRemove: () => void;
  onSave: () => void;
  onClose: () => void;
  children: ReactNode;
}) {
  const { t } = useTranslation();
  const form = useId();
  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (invalid) return;
    onSave();
    onClose();
  };
  return (
    <Modal
      title={title}
      onClose={onClose}
      footer={
        <>
          <button
            className="btn danger"
            onClick={() => {
              onRemove();
              onClose();
            }}
          >
            {removeLabel}
          </button>
          <span className="grow" />
          <button className="btn" onClick={onClose}>
            {t("common.cancel")}
          </button>
          <button type="submit" form={form} className="btn primary" disabled={invalid}>
            {t("common.save")}
          </button>
        </>
      }
    >
      <form id={form} className="form" noValidate onSubmit={submit}>
        {children}
      </form>
    </Modal>
  );
}

function ColorField({
  label,
  value,
  onChange,
}: {
  label: string;
  value: string;
  onChange: (c: string) => void;
}) {
  const { t } = useTranslation();
  return (
    <div className="field" role="group" aria-label={label}>
      <span>{label}</span>
      <div className="swatches">
        {DRAWING_COLORS.map((c) => (
          <button
            key={c}
            type="button"
            className={c === value.toLowerCase() ? "draw-color on" : "draw-color"}
            style={{ background: c }}
            aria-label={`${label} ${c}`}
            aria-pressed={c === value.toLowerCase()}
            onClick={() => onChange(c)}
          />
        ))}
        <input
          type="color"
          className="color-input"
          aria-label={`${label}: ${t("asset.propertyOtherColor")}`}
          title={t("asset.propertyOtherColor")}
          value={value}
          onChange={(e) => onChange(e.target.value)}
        />
      </div>
    </div>
  );
}

function LineFields({
  width,
  dash,
  onChange,
}: {
  width: number;
  dash: LineDash;
  onChange: (v: { width?: number; dash?: LineDash }) => void;
}) {
  const { t } = useTranslation();
  const { locale } = useApp();
  const widths = LINE_WIDTHS.includes(width) ? LINE_WIDTHS : [...LINE_WIDTHS, width].sort((a, b) => a - b);
  return (
    <div className="field-row">
      <label className="field">
        <span>{t("asset.propertyWidth")}</span>
        <select className="input" value={width} onChange={(e) => onChange({ width: Number(e.target.value) })}>
          {widths.map((w) => (
            <option key={w} value={w}>
              {w.toLocaleString(locale)} px
            </option>
          ))}
        </select>
      </label>
      <label className="field">
        <span>{t("asset.propertyDash")}</span>
        <select
          className="input"
          value={dash}
          onChange={(e) => onChange({ dash: e.target.value as LineDash })}
        >
          {LINE_DASHES.map((d) => (
            <option key={d} value={d}>
              {t(`asset.propertyDashes.${d}`)}
            </option>
          ))}
        </select>
      </label>
    </div>
  );
}

export function DrawingProperties({
  drawing,
  currency,
  rate,
  daily,
  onSave,
  onDelete,
  onClose,
}: {
  drawing: ChartDrawing;
  /** Prices are edited in the chart's currency and kept in USD. */
  currency: string;
  rate: number;
  daily: boolean;
  onSave: (d: ChartDrawing) => void;
  onDelete: () => void;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const { tool } = drawing;
  const [color, setColor] = useState(drawing.color);
  const [text, setText] = useState(drawing.text ?? "");
  const [style, setStyle] = useState(drawing.style);
  const [initial] = useState(() =>
    drawing.points.map((p) => ({
      price: String(Number((p.price * rate).toPrecision(10))),
      date: toDateField(p.t, daily),
    })),
  );
  const [fields, setFields] = useState(initial);
  const change = (s: Partial<ChartDrawing["style"]>) => setStyle((now) => ({ ...now, ...s }));
  const setField = (i: number, f: Partial<(typeof fields)[number]>) =>
    setFields((now) => now.map((x, j) => (j === i ? { ...x, ...f } : x)));

  // What wasn't touched keeps its exact value.
  const points = drawing.points.map((p, i) => ({
    t: fields[i].date === initial[i].date ? p.t : fromDateField(fields[i].date, daily),
    price: fields[i].price === initial[i].price ? p.price : Number(fields[i].price || NaN) / rate,
  }));
  const badPrice = (i: number) => !Number.isFinite(points[i].price);
  const levels = tool === "fib_retracement" ? RETRACEMENT : tool === "fib_projection" ? PROJECTION : null;
  const noLevel = levels !== null && levels.every((l) => style.hiddenLevels.includes(l.ratio));
  const invalid =
    points.some((p, i) => p.t === null || badPrice(i)) || noLevel || (tool === "text" && text.trim() === "");
  const fill = style.fill ?? DEFAULT_FILL[tool];

  return (
    <PropertiesModal
      title={t(`asset.drawingTools.${tool}`)}
      invalid={invalid}
      removeLabel={t("common.delete")}
      onRemove={onDelete}
      onClose={onClose}
      onSave={() =>
        onSave({
          ...drawing,
          color,
          style,
          text: tool === "text" ? text : drawing.text,
          points: points.map((p, i) => ({ ...p, t: p.t ?? drawing.points[i].t })),
        })
      }
    >
      {tool === "text" && (
        <div className="field-row">
          <label className="field">
            <span>{t("asset.drawingTools.text")}</span>
            <input className="input" maxLength={200} value={text} onChange={(e) => setText(e.target.value)} />
          </label>
          <label className="field">
            <span>{t("asset.propertyTextSize")}</span>
            <select
              className="input"
              value={style.textSize}
              onChange={(e) => change({ textSize: Number(e.target.value) })}
            >
              {[10, 13, 16, 20, 28, 40].map((n) => (
                <option key={n} value={n}>
                  {n} px
                </option>
              ))}
            </select>
          </label>
        </div>
      )}
      {!levels && <ColorField label={t("asset.drawingColor")} value={color} onChange={setColor} />}
      {tool !== "text" && <LineFields width={style.width} dash={style.dash} onChange={change} />}
      {fill !== undefined && (
        <label className="field">
          <span>
            {t("asset.propertyFill")}: {fill}%
          </span>
          <input
            type="range"
            min={0}
            max={100}
            value={fill}
            onChange={(e) => change({ fill: Number(e.target.value) })}
          />
        </label>
      )}
      {levels && (
        <fieldset className="field">
          <legend>{t("asset.propertyLevels")}</legend>
          <div className="level-checks">
            {levels.map((l) => (
              <label key={l.ratio} className="check">
                <input
                  type="checkbox"
                  checked={!style.hiddenLevels.includes(l.ratio)}
                  onChange={(e) =>
                    change({
                      hiddenLevels: e.target.checked
                        ? style.hiddenLevels.filter((x) => x !== l.ratio)
                        : [...style.hiddenLevels, l.ratio],
                    })
                  }
                />
                <span style={{ color: l.color }}>{l.ratio}</span>
              </label>
            ))}
          </div>
        </fieldset>
      )}
      {/* A brush stroke has dozens of points: it is moved on the chart. */}
      {tool !== "brush" &&
        fields.map((f, i) => {
          const point = fields.length > 1 ? `${t("asset.propertyPoint", { n: i + 1 })}: ` : "";
          return (
            <div key={i} className="field-row">
              <label className="field">
                <span>
                  {point}
                  {t("asset.propertyPrice", { currency })}
                </span>
                <input
                  className="input"
                  type="number"
                  step="any"
                  aria-invalid={badPrice(i)}
                  value={f.price}
                  onChange={(e) => setField(i, { price: e.target.value })}
                />
              </label>
              {tool !== "horizontal_line" && (
                <label className="field">
                  <span>{t("asset.propertyDate")}</span>
                  <input
                    className="input"
                    type={daily ? "date" : "datetime-local"}
                    aria-invalid={points[i].t === null}
                    value={f.date}
                    onChange={(e) => setField(i, { date: e.target.value })}
                  />
                </label>
              )}
            </div>
          );
        })}
    </PropertiesModal>
  );
}

export function IndicatorProperties({
  id,
  value,
  onSave,
  onClose,
}: {
  id: IndicatorId;
  value: IndicatorSetting;
  onSave: (s: IndicatorSetting) => void;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const def = INDICATORS[id];
  const toTexts = (ps: (number | null)[]) => ps.map((p) => (p === null ? "" : String(p)));
  const [texts, setTexts] = useState(() => toTexts(value.params));
  const [look, setLook] = useState<Omit<IndicatorSetting, "on" | "params">>(() => ({
    colors: value.colors,
    upDown: value.upDown,
    width: value.width,
    dash: value.dash,
  }));
  const params = texts.map((x) => (x.trim() === "" ? null : Number(x)));
  const invalid = !validParams(id, params);
  const colors = look.colors ?? def.colors;
  const upDown = look.upDown ?? [cssVar("--up") || "#16c784", cssVar("--down") || "#ea3943"];
  const setColor = (i: number, c: string) =>
    setLook({ ...look, colors: colors.map((x, j) => (j === i ? c : x)) });
  const setUpDown = (i: number, c: string) =>
    setLook({ ...look, upDown: i === 0 ? [c, upDown[1]] : [upDown[0], c] });

  const param = (i: number) => {
    const p = def.params[i];
    return (
      <label key={`p${i}`} className="field">
        <span>
          {t(`asset.indicatorParams.${p.label}`)}
          {def.optionalParams && ` ${i + 1}`}
        </span>
        <input
          className="input"
          type="number"
          min={p.min}
          max={p.max}
          step={p.decimal ? 0.1 : 1}
          aria-invalid={invalid}
          placeholder={def.optionalParams ? t("asset.propertyLineOff") : undefined}
          value={texts[i]}
          onChange={(e) => setTexts(texts.map((x, j) => (j === i ? e.target.value : x)))}
        />
      </label>
    );
  };
  const lineColor = (i: number, label: string) => (
    <ColorField key={`c${i}`} label={label} value={colors[i]} onChange={(c) => setColor(i, c)} />
  );

  return (
    <PropertiesModal
      title={t(`asset.indicator.${id}`)}
      invalid={invalid}
      removeLabel={t("common.remove")}
      onRemove={() => onSave({ ...value, on: false })}
      onClose={onClose}
      onSave={() => onSave({ on: value.on, params, ...look })}
    >
      {def.optionalParams ? (
        // Each period is a line of its own, with its color.
        def.params.map((_, i) => (
          <div key={i} className="field-row">
            {param(i)}
            {lineColor(i, `${t("asset.drawingColor")} ${i + 1}`)}
          </div>
        ))
      ) : (
        <>
          {def.params.length > 0 && <div className="field-row">{def.params.map((_, i) => param(i))}</div>}
          {colors.map((_, i) =>
            lineColor(
              i,
              colors.length > 1 ? `${t("asset.drawingColor")}: ${lineName(id, i)}` : t("asset.drawingColor"),
            ),
          )}
        </>
      )}
      {def.upDown && (
        <div className="field-row">
          <ColorField label={t("asset.propertyUp")} value={upDown[0]} onChange={(c) => setUpDown(0, c)} />
          <ColorField label={t("asset.propertyDown")} value={upDown[1]} onChange={(c) => setUpDown(1, c)} />
        </div>
      )}
      {colors.length > 0 && (
        <LineFields
          width={look.width ?? 1}
          dash={look.dash ?? "solid"}
          onChange={(v) => setLook({ ...look, ...v })}
        />
      )}
      <button
        type="button"
        className="link small"
        onClick={() => {
          setTexts(toTexts(defaultParams(id)));
          setLook({});
        }}
      >
        {t("asset.indicatorReset")}
      </button>
    </PropertiesModal>
  );
}
