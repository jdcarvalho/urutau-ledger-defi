import type { ReactNode } from "react";

/**
 * One line of the notices above the screen: icon, title over its explanation, actions on the right
 * and ✕ in the corner. All notices share it, so several at once read as a list.
 */
export function Notice({
  className = "",
  icon,
  title,
  text,
  urgent = false,
  closeLabel,
  onClose,
  children,
}: {
  className?: string;
  icon: string;
  title: string;
  text?: string;
  urgent?: boolean;
  closeLabel?: string;
  onClose?: () => void;
  children?: ReactNode;
}) {
  return (
    <div className={`notice ${urgent ? "urgent " : ""}${className}`} role={urgent ? "alert" : "status"}>
      <span className="notice-icon" aria-hidden="true">
        {icon}
      </span>
      <span className="notice-text">
        <strong>{title}</strong>
        {text && <small className="muted">{text}</small>}
      </span>
      {children && <span className="notice-actions">{children}</span>}
      {onClose && (
        <button className="icon-btn notice-close" aria-label={closeLabel} title={closeLabel} onClick={onClose}>
          ✕
        </button>
      )}
    </div>
  );
}
