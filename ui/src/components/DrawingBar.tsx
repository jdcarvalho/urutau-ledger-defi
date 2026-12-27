import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import type { ChartDrawing } from "../bindings/ChartDrawing";
import type { DrawingTool } from "../bindings/DrawingTool";
import { DRAWING_COLORS, DRAWING_TOOLS } from "../lib/drawings";

const dot = (x: number, y: number) => <circle cx={x} cy={y} r="1.6" fill="currentColor" stroke="none" />;

const ICONS: Record<
  DrawingTool | "undo" | "redo" | "copy" | "paste" | "magnet" | "hide" | "trash" | "full" | "properties",
  ReactNode
> = {
  trend_line: (
    <>
      <path d="M4 14 14 4" />
      {dot(4, 14)}
      {dot(14, 4)}
    </>
  ),
  ray: (
    <>
      <path d="M4 14 16 2" />
      {dot(4, 14)}
      {dot(9, 9)}
    </>
  ),
  horizontal_line: (
    <>
      <path d="M2 9h14" />
      {dot(9, 9)}
    </>
  ),
  channel: <path d="M2 11 11 2M7 16l9-9" />,
  rectangle: <path d="M3 5h12v8H3z" />,
  fib_retracement: (
    <>
      <path d="M2 3h14M2 7h14M2 11h14M2 15h14" />
      <path d="M4 15 14 3" strokeDasharray="2 2" />
    </>
  ),
  fib_projection: (
    <>
      <path d="M8 3h8M8 6.5h8M10 10h6" />
      <path d="m2 16 4-8 3 5 3-6" strokeDasharray="2 2" />
    </>
  ),
  brush: <path d="M3 14c3 1 3-4 6-5s2 3 6-6" />,
  text: <path d="M4 5V3h10v2M9 3v12M7 15h4" />,
  undo: <path d="M7 3 3 7l4 4M3 7h8a4 4 0 0 1 0 8H7" />,
  redo: <path d="m11 3 4 4-4 4M15 7H7a4 4 0 0 0 0 8h4" />,
  copy: <path d="M7 6h8v9H7zM4 12H3V3h8v1" />,
  paste: <path d="M6 4H4v11h10V4h-2M6 2.5h6v3H6zM7 9h4M7 12h4" />,
  magnet: <path d="M4 3v6a5 5 0 0 0 10 0V3h-3v6a2 2 0 0 1-4 0V3zM4 6h3M11 6h3" />,
  hide: (
    <>
      <path d="M2 9s3-5 7-5 7 5 7 5-3 5-7 5-7-5-7-5z" />
      <circle cx="9" cy="9" r="2" />
    </>
  ),
  trash: <path d="M3 5h12M7 5V3h4v2M5 5l1 10h6l1-10" />,
  properties: (
    <>
      <path d="M2 5h7M13 5h3M2 13h3M9 13h7" />
      <circle cx="11" cy="5" r="2" />
      <circle cx="7" cy="13" r="2" />
    </>
  ),
  full: <path d="M3 7V3h4M11 3h4v4M15 11v4h-4M7 15H3v-4" />,
};

function Tool({
  icon,
  label,
  on,
  disabled,
  onClick,
}: {
  icon: keyof typeof ICONS;
  label: string;
  on?: boolean;
  disabled?: boolean;
  onClick: () => void;
}) {
  return (
    <button
      className={on ? "draw-tool on" : "draw-tool"}
      aria-label={label}
      aria-pressed={on}
      title={label}
      disabled={disabled}
      onClick={onClick}
    >
      <svg
        viewBox="0 0 18 18"
        width="18"
        height="18"
        fill="none"
        stroke="currentColor"
        strokeWidth="1.3"
        aria-hidden="true"
      >
        {ICONS[icon]}
      </svg>
    </button>
  );
}

/** Vertical bar beside the chart: drawing tools, magnet, hide, clear and full screen. */
export function DrawingBar({
  tool,
  magnet,
  hidden,
  full,
  count,
  onTool,
  onMagnet,
  onHidden,
  onClear,
  onUndo,
  onRedo,
  onPaste,
  onFull,
}: {
  tool: DrawingTool | null;
  magnet: boolean;
  hidden: boolean;
  full: boolean;
  count: number;
  onTool: (t: DrawingTool | null) => void;
  onMagnet: () => void;
  onHidden: () => void;
  onClear: () => void;
  /** Undefined with nothing to undo or redo. */
  onUndo?: () => void;
  onRedo?: () => void;
  /** Undefined with nothing copied. */
  onPaste?: () => void;
  onFull: () => void;
}) {
  const { t } = useTranslation();
  return (
    <div className="draw-bar" role="toolbar" aria-orientation="vertical" aria-label={t("asset.drawings")}>
      {DRAWING_TOOLS.map((k) => (
        <Tool
          key={k}
          icon={k}
          label={t(`asset.drawingTools.${k}`)}
          on={tool === k}
          onClick={() => onTool(tool === k ? null : k)}
        />
      ))}
      <hr />
      <Tool icon="undo" label={t("asset.drawingUndo")} disabled={!onUndo} onClick={() => onUndo?.()} />
      <Tool icon="redo" label={t("asset.drawingRedo")} disabled={!onRedo} onClick={() => onRedo?.()} />
      <Tool icon="paste" label={t("asset.drawingPaste")} disabled={!onPaste} onClick={() => onPaste?.()} />
      <Tool icon="magnet" label={t("asset.drawingMagnet")} on={magnet} onClick={onMagnet} />
      <Tool
        icon="hide"
        label={t("asset.drawingHide")}
        on={hidden}
        disabled={count === 0}
        onClick={onHidden}
      />
      <Tool icon="trash" label={t("asset.drawingClear")} disabled={count === 0} onClick={onClear} />
      <hr />
      <Tool
        icon="full"
        label={t(full ? "asset.chartFullExit" : "asset.chartFull")}
        on={full}
        onClick={onFull}
      />
    </div>
  );
}

/** Color, text, copy, properties and delete for the selected drawing. */
export function DrawingEditor({
  drawing,
  onChange,
  onCopy,
  onProperties,
  onDelete,
}: {
  drawing: ChartDrawing;
  onChange: (d: ChartDrawing) => void;
  onCopy: () => void;
  onProperties: () => void;
  onDelete: () => void;
}) {
  const { t } = useTranslation();
  const fib = drawing.tool === "fib_retracement" || drawing.tool === "fib_projection";
  return (
    <div className="draw-editor" role="toolbar" aria-label={t(`asset.drawingTools.${drawing.tool}`)}>
      {drawing.tool === "text" && (
        <input
          className="input small"
          autoFocus
          maxLength={200}
          aria-label={t("asset.drawingText")}
          value={drawing.text ?? ""}
          onFocus={(e) => e.target.select()}
          onChange={(e) => onChange({ ...drawing, text: e.target.value })}
        />
      )}
      {!fib &&
        DRAWING_COLORS.map((c) => (
          <button
            key={c}
            className={c === drawing.color ? "draw-color on" : "draw-color"}
            style={{ background: c }}
            aria-label={`${t("asset.drawingColor")} ${c}`}
            aria-pressed={c === drawing.color}
            onClick={() => onChange({ ...drawing, color: c })}
          />
        ))}
      {fib && <span className="small">{t(`asset.drawingTools.${drawing.tool}`)}</span>}
      <Tool icon="copy" label={t("asset.drawingCopy")} onClick={onCopy} />
      <Tool icon="properties" label={t("asset.properties")} onClick={onProperties} />
      <Tool icon="trash" label={t("asset.drawingDelete")} onClick={onDelete} />
    </div>
  );
}
