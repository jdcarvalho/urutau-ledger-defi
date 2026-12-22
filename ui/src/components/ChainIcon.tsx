import { useTranslation } from "react-i18next";

/**
 * Network marks drawn in the app (no download, works offline): each network's color and a simple
 * glyph that recalls its logo.
 */
const MARKS: Record<string, { bg: string; glyph: React.ReactNode }> = {
  ethereum: {
    bg: "#627EEA",
    glyph: (
      <g fill="#fff">
        <path d="M8 2.6 4.9 8.1 8 9.9l3.1-1.8z" opacity=".9" />
        <path d="M8 10.6 4.9 8.8 8 13.4l3.1-4.6z" />
      </g>
    ),
  },
  base: {
    bg: "#0052FF",
    glyph: <path fill="#fff" d="M8 13.2A5.2 5.2 0 1 0 2.86 7.2h6.9v1.6h-6.9A5.2 5.2 0 0 0 8 13.2z" />,
  },
  arbitrum: {
    bg: "#213147",
    glyph: (
      <g fill="none" strokeWidth="1.6" strokeLinecap="round">
        <path d="M4.6 12.2 8 3.8l3.4 8.4" stroke="#28A0F0" />
        <path d="M6.3 8.6 8.9 12.2" stroke="#fff" />
      </g>
    ),
  },
  polygon: {
    bg: "#8247E5",
    glyph: (
      <path
        fill="none"
        stroke="#fff"
        strokeWidth="1.4"
        strokeLinejoin="round"
        d="M8 3.6 11.8 5.8v4.4L8 12.4 4.2 10.2V5.8z"
      />
    ),
  },
  optimism: {
    bg: "#FF0420",
    glyph: (
      <text
        x="8"
        y="10.6"
        textAnchor="middle"
        fontSize="7"
        fontWeight="800"
        fill="#fff"
        fontFamily="system-ui, sans-serif"
      >
        OP
      </text>
    ),
  },
};

export function ChainIcon({ chain, size = 16 }: { chain: string; size?: number }) {
  const { t } = useTranslation();
  const name = t(`defi.chainNames.${chain}`, chain);
  const mark = MARKS[chain];
  return (
    <svg className="chain-icon" width={size} height={size} viewBox="0 0 16 16" role="img" aria-label={name}>
      <title>{name}</title>
      <circle cx="8" cy="8" r="8" fill={mark?.bg ?? "var(--muted)"} />
      {mark ? (
        mark.glyph
      ) : (
        <text x="8" y="11" textAnchor="middle" fontSize="8" fontWeight="700" fill="#fff">
          {chain.charAt(0).toUpperCase()}
        </text>
      )}
    </svg>
  );
}

/** The networks of an account, overlapping like avatars. */
export function ChainIcons({ chains, size = 16 }: { chains: string[]; size?: number }) {
  if (!chains.length) return null;
  return (
    <span className="chain-icons">
      {chains.map((c) => (
        <ChainIcon key={c} chain={c} size={size} />
      ))}
    </span>
  );
}
