const PATHS = {
  panel: (
    <>
      <rect x="1.5" y="2.5" width="13" height="11" rx="1.8" />
      <path d="M6 2.5v11" />
    </>
  ),
  dashboard: (
    <>
      <rect x="1.5" y="1.5" width="5.5" height="7" rx="1.2" />
      <rect x="9" y="1.5" width="5.5" height="4" rx="1.2" />
      <rect x="1.5" y="10.5" width="5.5" height="4" rx="1.2" />
      <rect x="9" y="7.5" width="5.5" height="7" rx="1.2" />
    </>
  ),
  deposits: (
    <>
      <path d="M8 1.8v6.4M5.4 5.8 8 8.4l2.6-2.6" />
      <path d="M1.8 9.2v3.3c0 .9.7 1.6 1.6 1.6h9.2c.9 0 1.6-.7 1.6-1.6V9.2h-3.4l-1 1.8H6.2l-1-1.8z" />
    </>
  ),
  addAccount: (
    <>
      <circle cx="8" cy="8" r="6.3" />
      <path d="M8 5.2v5.6M5.2 8h5.6" />
    </>
  ),
  addWallet: (
    <>
      <path d="M14 7V5.6c0-.8-.6-1.4-1.4-1.4H3.2A1.4 1.4 0 0 1 3.2 1.6h8.2v2.6M1.8 3v9c0 .8.6 1.4 1.4 1.4h4.6" />
      <path d="M12 9.2v5.2M9.4 11.8h5.2" />
    </>
  ),
  tax: (
    <>
      <path d="M3 1.6h10v12.8l-1.7-1.1-1.6 1.1L8 13.3l-1.7 1.1-1.6-1.1L3 14.4z" />
      <path d="M5.6 5h4.8M5.6 8h4.8" />
    </>
  ),
  preferences: (
    <>
      <path d="M1.8 4.5h6.4M12 4.5h2.2M1.8 11.5H4M7.8 11.5h6.4" />
      <circle cx="10.1" cy="4.5" r="1.9" />
      <circle cx="5.9" cy="11.5" r="1.9" />
    </>
  ),
  donate: <path d="M8 13.8 2.6 8.4a3.4 3.4 0 0 1 4.8-4.8l.6.6.6-.6a3.4 3.4 0 0 1 4.8 4.8z" />,
};

/** Line icons of the sidebar, in the color of the text around them. */
export function NavIcon({ name }: { name: keyof typeof PATHS }) {
  return (
    <svg
      className="nav-icon"
      viewBox="0 0 16 16"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      {PATHS[name]}
    </svg>
  );
}
