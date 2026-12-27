import { useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { clampWidth, dragTo, loadSidebar, saveSidebar, SIDEBAR, type SidebarSize } from "../lib/sidebar";
import { NavIcon } from "./NavIcon";

/** Sidebar shell: the button that collapses it to icons and the edge that resizes it. */
export function SidebarFrame({ children }: { children: (collapsed: boolean) => React.ReactNode }) {
  const { t } = useTranslation();
  const [size, setSize] = useState(loadSidebar);
  const [dragging, setDragging] = useState(false);
  const frame = useRef<HTMLDivElement>(null);
  const { collapsed } = size;

  const update = (next: SidebarSize) => {
    setSize(next);
    saveSidebar(next);
  };
  const stop = () => {
    if (!dragging) return;
    setDragging(false);
    saveSidebar(size);
  };
  const onKeyDown = (e: React.KeyboardEvent) => {
    const step = e.key === "ArrowRight" ? 10 : e.key === "ArrowLeft" ? -10 : 0;
    if (!step) return;
    e.preventDefault();
    if (collapsed) {
      if (step > 0) update({ ...size, collapsed: false });
    } else if (step < 0 && size.width <= SIDEBAR.min) update({ ...size, collapsed: true });
    else update({ ...size, width: clampWidth(size.width + step) });
  };

  const label = t(collapsed ? "sidebar.expand" : "sidebar.collapse");
  const width = collapsed ? SIDEBAR.collapsed : size.width;
  return (
    <div
      ref={frame}
      className={`sidebar-frame ${collapsed ? "collapsed" : ""} ${dragging ? "resizing" : ""}`}
      style={{ width }}
    >
      <nav className="sidebar" aria-label={t("sidebar.wallets")}>
        <button
          className="icon-btn sidebar-toggle"
          aria-label={label}
          aria-expanded={!collapsed}
          title={label}
          onClick={() => update({ ...size, collapsed: !collapsed })}
        >
          <NavIcon name="panel" />
        </button>
        {children(collapsed)}
      </nav>
      <div
        className="sidebar-edge"
        role="separator"
        aria-orientation="vertical"
        aria-label={t("sidebar.resize")}
        aria-valuemin={SIDEBAR.collapsed}
        aria-valuemax={SIDEBAR.max}
        aria-valuenow={width}
        title={t("sidebar.resizeHint")}
        tabIndex={0}
        onKeyDown={onKeyDown}
        onDoubleClick={() => update({ width: SIDEBAR.initial, collapsed: false })}
        onPointerDown={(e) => {
          if (e.button !== 0) return;
          e.preventDefault();
          e.currentTarget.setPointerCapture?.(e.pointerId);
          setDragging(true);
        }}
        onPointerMove={(e) => {
          if (!dragging || !frame.current) return;
          const x = e.clientX - frame.current.getBoundingClientRect().left;
          setSize((s) => dragTo(s, x));
        }}
        onPointerUp={stop}
        onPointerCancel={stop}
      />
    </div>
  );
}
