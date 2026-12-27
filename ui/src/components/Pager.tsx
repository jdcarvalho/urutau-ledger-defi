import { useTranslation } from "react-i18next";

/** Previous / next buttons of a paged list; nothing when it all fits in one page. */
export function Pager({
  page,
  pageSize,
  total,
  onPage,
}: {
  /** Zero-based. */
  page: number;
  pageSize: number;
  total: number;
  onPage: (page: number) => void;
}) {
  const { t } = useTranslation();
  const pages = Math.ceil(total / pageSize);
  if (pages <= 1) return null;
  return (
    <nav className="pager" aria-label={t("pager.label")}>
      <span className="muted small" aria-live="polite">
        {t("pager.range", {
          from: page * pageSize + 1,
          to: Math.min(total, (page + 1) * pageSize),
          total,
        })}
      </span>
      <button className="btn small" disabled={page === 0} onClick={() => onPage(page - 1)}>
        ‹ {t("pager.previous")}
      </button>
      <span className="small">{t("pager.page", { page: page + 1, pages })}</span>
      <button className="btn small" disabled={page >= pages - 1} onClick={() => onPage(page + 1)}>
        {t("pager.next")} ›
      </button>
    </nav>
  );
}
