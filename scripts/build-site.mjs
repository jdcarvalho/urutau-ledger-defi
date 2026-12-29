// Builds the website (download page, FAQ, guides, support) from site-src/.
//
// Landing page: site-src/index.template.html. A translatable element carries `data-t` and starts
// with ⟦English⟧⟦Português⟧; an attribute value may also be ⟦English⟧⟦Português⟧. Placeholders:
// {{SITE}}, {{ROOT}} (path to the site root), {{LANG}}, {{CANONICAL}}, {{OG_LOCALE}}, {{JSONLD}},
// {{FAQ}} and {{GUIDE_CARDS}} (from site-src/faq.json and the guides). Donations go through
// pay.urutau.xyz: the site shows no wallet addresses.
//
// Pages: site-src/pages/*.html, one language each (e.g. the Brazilian income tax page). Same JSON
// header as a guide, with "slug" (the full path, e.g. "pt/imposto-de-renda-cripto/") and "lang".
//
// Guides: site-src/guides/en/*.html and site-src/guides/pt/*.html. Each starts with a JSON
// comment: <!-- {"id": "...", "slug": "...", "title": "...", "description": "...",
// "date": "YYYY-MM-DD"} -->. The same id pairs the English and Portuguese versions. The optional
// "group": "compare" marks a comparison with another product: listed apart from the practical guides.
//
// Output, all static so search engines and agents read it without running JavaScript:
//   site/index.html, site/pt/index.html          landing page in English and Portuguese
//   site/guides/…, site/pt/guias/…                guides and their index pages
//   site/community/, site/pt/comunidade/          community page (bug reports, feature requests)
//   site/<slug>                                   one-language pages from site-src/pages/*.html
//   site/i18n.js                                  landing texts in both languages (switch in place)
//   site/robots.txt, site/sitemap.xml, site/llms.txt
//   site/llms-full.txt                            llms.txt plus the whole FAQ, guides and pages as
//                                                 Markdown, for AI agents (one request, no HTML)
//
// Cache busting: GitHub Pages serves every file with max-age=600, so each page links style.css,
// app.js, i18n.js and icon.png as "?v=<content hash>". A changed file gets a new URL and is fetched
// together with the new page, instead of mixing an old script with a new page. Editing one of
// those files therefore needs a rebuild (the --check run catches it).
//
//   node scripts/build-site.mjs          write the files
//   node scripts/build-site.mjs --check  fail if they are out of date
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { createHash } from "node:crypto";
import { dirname } from "node:path";
import { fileURLToPath } from "node:url";

/** Public address of the site. */
export const SITE = "https://urutau.xyz/";
const REPO = "https://github.com/jdcarvalho/urutau-ledger-defi";

const root = new URL("..", import.meta.url);
const read = (p) => readFileSync(new URL(p, root), "utf8");
const esc = (s) => s.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
const strip = (html) => html.replace(/<[^>]+>/g, "").replace(/\s+/g, " ").trim();

// ---------- data ----------

const FAQ = JSON.parse(read("site-src/faq.json"));

function loadGuides(lang) {
  const dir = new URL(`site-src/guides/${lang}/`, root);
  return readdirSync(dir)
    .filter((f) => f.endsWith(".html"))
    .sort()
    .map((f) => {
      const src = readFileSync(new URL(f, dir), "utf8");
      const m = src.match(/^<!--\s*(\{[\s\S]*?\})\s*-->\n/);
      if (!m) throw new Error(`guide ${lang}/${f}: missing JSON header`);
      const meta = JSON.parse(m[1]);
      for (const k of ["id", "slug", "title", "description", "date"]) {
        if (!meta[k]) throw new Error(`guide ${lang}/${f}: missing "${k}"`);
      }
      return { ...meta, lang, body: src.slice(m[0].length).trim() };
    });
}
const GUIDES = { en: loadGuides("en"), pt: loadGuides("pt") };
for (const g of GUIDES.en) {
  if (!GUIDES.pt.some((p) => p.id === g.id)) throw new Error(`guide ${g.id}: no Portuguese version`);
}
for (const g of GUIDES.pt) {
  if (!GUIDES.en.some((p) => p.id === g.id)) throw new Error(`guide ${g.id}: no English version`);
}
const ORDER = GUIDES.en.map((g) => g.id);
const isCompare = (g) => g.group === "compare";
for (const g of GUIDES.en) {
  if (isCompare(g) !== isCompare(GUIDES.pt.find((p) => p.id === g.id))) throw new Error(`guide ${g.id}: "group" differs between languages`);
}
const guide = (lang, id) => GUIDES[lang].find((g) => g.id === id);
const guidesIndexPath = (lang) => (lang === "pt" ? "pt/guias/" : "guides/");
const guidePath = (g) => `${guidesIndexPath(g.lang)}${g.slug}/`;
const communityPath = (lang) => (lang === "pt" ? "pt/comunidade/" : "community/");

// ---------- landing page ----------

function faqHtml() {
  return FAQ.map(
    (f) =>
      `          <details class="faq-item">\n` +
      `            <summary data-t>⟦${f.q.en}⟧⟦${f.q.pt}⟧</summary>\n` +
      `            <div class="faq-a" data-t>⟦${f.a.en}⟧⟦${f.a.pt}⟧</div>\n` +
      `          </details>`,
  ).join("\n");
}

function guideCardsHtml() {
  return ORDER.filter((id) => !isCompare(guide("en", id))).map((id) => {
    const en = guide("en", id);
    const pt = guide("pt", id);
    return (
      `            <a class="guide-card" href="⟦/${guidePath(en)}⟧⟦/${guidePath(pt)}⟧">\n` +
      `              <span class="guide-kicker" data-t>⟦Guide⟧⟦Guia⟧</span>\n` +
      `              <h3 data-t>⟦${en.title}⟧⟦${pt.title}⟧</h3>\n` +
      `              <p data-t>⟦${en.description}⟧⟦${pt.description}⟧</p>\n` +
      `              <span class="more" data-t>⟦Read the guide →⟧⟦Ler o guia →⟧</span>\n` +
      `            </a>`
    );
  }).join("\n");
}

const template = read("site-src/index.template.html")
  .replace("{{FAQ}}", faqHtml())
  .replace("{{GUIDE_CARDS}}", guideCardsHtml());

const ELEMENT = /<(\w+)([^>]*?)\sdata-t([^>]*)>⟦([\s\S]*?)⟧⟦([\s\S]*?)⟧/g;
const ATTRIBUTE = /<(\w+)([^>]*?)\s([\w-]+)="⟦([^⟧"]*)⟧⟦([^⟧"]*)⟧"/g;

/** The landing page in one language, plus every translatable text of both, by key. */
function render(which) {
  const dict = { en: {}, pt: {} };
  let n = 0;
  let html = template.replace(ELEMENT, (_, tag, before, after, en, pt) => {
    const key = `t${++n}`;
    Object.assign(dict.en, { [key]: en });
    Object.assign(dict.pt, { [key]: pt });
    return `<${tag}${before} data-i18n="${key}"${after}>${which === "en" ? en : pt}`;
  });
  html = html.replace(ATTRIBUTE, (_, tag, before, attr, en, pt) => {
    const key = `a${++n}`;
    Object.assign(dict.en, { [key]: en });
    Object.assign(dict.pt, { [key]: pt });
    return `<${tag}${before} ${attr}="${which === "en" ? en : pt}" data-i18n-attr="${attr}:${key}"`;
  });
  if (/[⟦⟧]/.test(html)) {
    const at = html.search(/[⟦⟧]/);
    throw new Error(`unconverted marker near: ${html.slice(Math.max(0, at - 80), at + 80)}`);
  }
  return { html, dict, count: n };
}

const ldScript = (data) => `<script type="application/ld+json">\n${JSON.stringify(data, null, 2)}\n    </script>`;

// Structured data (schema.org) so search engines and agents know what the page offers.
/** The project as the author and publisher of the app and the site. */
const ORG = {
  "@type": "Organization",
  name: "Urutau Ledger & DeFi",
  url: SITE,
  logo: `${SITE}icon.png`,
  sameAs: [REPO],
};

function landingLd(lang) {
  const pt = lang === "pt";
  const url = pt ? `${SITE}pt/` : SITE;
  const app = {
    "@type": "SoftwareApplication",
    name: "Urutau Ledger & DeFi",
    alternateName: "Urutau",
    applicationCategory: "FinanceApplication",
    applicationSubCategory: pt ? "Acompanhamento de portfólio cripto" : "Crypto portfolio tracker",
    operatingSystem: "macOS 12+, Windows 10, Windows 11, Linux",
    description: pt
      ? "App desktop gratuito e de código aberto que acompanha portfólios de criptomoedas e posições na Aave V3 localmente: custo médio, capital próprio, alavancagem e gastos separados na Aave, Missão Bitcoin e caixa-alvo com rebalanceamento. Sem conta, sem servidor, sem telemetria."
      : "Free, open-source desktop app that tracks crypto portfolios and Aave V3 positions locally: average cost, own capital, leverage and expenses kept apart on Aave, a Bitcoin Mission and a cash target with rebalancing. No account, no server, no telemetry.",
    url,
    downloadUrl: `${REPO}/releases/latest`,
    installUrl: `${url}#download`,
    releaseNotes: `${REPO}/blob/main/CHANGELOG.md`,
    softwareHelp: { "@type": "CreativeWork", url: `${SITE}${guidesIndexPath(lang)}` },
    author: ORG,
    publisher: ORG,
    image: `${SITE}og.png`,
    screenshot: `${SITE}img/chart-${lang}.webp`,
    inLanguage: ["en", "pt-BR"],
    isAccessibleForFree: true,
    license: "https://www.gnu.org/licenses/agpl-3.0.html",
    offers: { "@type": "Offer", price: "0", priceCurrency: "USD" },
    featureList: pt
      ? [
          "Custo médio e P&L realizado e não realizado",
          "Dashboard com health factor, alavancagem e preço de liquidação de cada conta Aave",
          "Posições na Aave V3 em 11 redes, somente leitura, por endereço público ou ENS",
          "Capital próprio, alavancagem e gastos separados na Aave",
          "Relatório para o Imposto de Renda e a DeCripto (Brasil)",
          "Importação do histórico de transações do CoinMarketCap (CSV)",
          "Gráfico de velas de 15 minutos a 1 mês com 23 indicadores",
          "Desenhos no gráfico salvos por moeda, com retração e projeção de Fibonacci",
          "Missão Bitcoin com marcos",
          "Caixa-alvo com sugestão de rebalanceamento",
          "Cotações do CoinGecko ou CoinMarketCap com Binance de reserva",
          "Bloqueio com Touch ID, Windows Hello ou senha do Linux",
          "Criptografia opcional do banco de dados e dos backups automáticos (SQLCipher), com chave de recuperação",
          "Exportação e importação em JSON documentado",
        ]
      : [
          "Average cost and realized and unrealized P&L",
          "Dashboard with the health factor, leverage and liquidation price of every Aave account",
          "Read-only Aave V3 positions on 11 networks by public address or ENS",
          "Own capital, leverage and expenses kept apart on Aave",
          "Brazilian income tax and DeCripto report",
          "Import of the CoinMarketCap transaction history (CSV)",
          "Candlestick charts from 15 minutes to 1 month with 23 indicators",
          "Chart drawings saved per coin, with Fibonacci retracement and projection",
          "Bitcoin Mission with milestones",
          "Cash target with rebalancing suggestions",
          "Quotes from CoinGecko or CoinMarketCap with Binance fallback",
          "Lock with Touch ID, Windows Hello or the Linux password",
          "Optional encryption of the database and automatic backups (SQLCipher), with a recovery key",
          "Export and import as documented JSON",
        ],
    sameAs: [REPO],
  };
  const faq = {
    "@type": "FAQPage",
    inLanguage: pt ? "pt-BR" : "en",
    mainEntity: FAQ.map((f) => ({
      "@type": "Question",
      name: strip(f.q[lang]),
      acceptedAnswer: { "@type": "Answer", text: strip(f.a[lang]) },
    })),
  };
  const site = {
    "@type": "WebSite",
    name: "Urutau Ledger & DeFi",
    alternateName: "Urutau",
    url: SITE,
    inLanguage: ["en", "pt-BR"],
    publisher: ORG,
  };
  return ldScript({ "@context": "https://schema.org", "@graph": [app, faq, site] });
}

/** Lets search engines and AI answers quote long snippets and show the large preview image. */
const ROBOTS = "index, follow, max-snippet:-1, max-image-preview:large, max-video-preview:-1";

const GENERATED = "<!-- Generated by scripts/build-site.mjs from site-src/. Do not edit. -->";
function fillPlaceholders(html, fill) {
  return html.replace(/\{\{(\w+)\}\}/g, (m, k) => {
    if (!(k in fill)) throw new Error(`unknown placeholder ${m}`);
    return fill[k];
  });
}

function landing(lang) {
  const { html } = render(lang);
  const pt = lang === "pt";
  const out = fillPlaceholders(html, {
    SITE,
    ROOT: pt ? "../" : "",
    LANG: pt ? "pt-BR" : "en",
    CANONICAL: pt ? `${SITE}pt/` : SITE,
    OG_LOCALE: pt ? "pt_BR" : "en_US",
    JSONLD: landingLd(lang),
    ROBOTS,
  });
  return out.replace(/^<!DOCTYPE html>\n/, `<!DOCTYPE html>\n${GENERATED}\n`);
}

// ---------- guides ----------

const T = {
  en: {
    home: "/",
    features: "Features",
    guides: "Guides",
    faq: "FAQ",
    download: "Download",
    community: "Community",
    support: "Support",
    skip: "Skip to content",
    sections: "Sections",
    language: "Language",
    read: (min) => `${min} min read`,
    updated: "Updated",
    ctaTitle: "Try it on your own data",
    ctaText:
      "Urutau is free and open source, for macOS, Windows and Linux. It runs entirely on your computer: no account, no server, and it never asks for a private key.",
    ctaButton: "Download Urutau",
    more: "More guides",
    compareTitle: "Comparisons",
    compareLead: "Urutau next to other portfolio trackers: what each one does better and when to choose it.",
    indexTitle: "Guides",
    indexLead:
      "Practical guides on tracking a crypto portfolio and Aave V3 positions: real profit, health factor and privacy, plus comparisons with other trackers.",
    indexDescription:
      "Practical guides on tracking a crypto portfolio and Aave V3 positions: real profit on leveraged positions, health factor, privacy, and comparisons with rotki, CoinStats, DeBank and Delta.",
    license: "Free software under the AGPL-3.0-or-later license.",
    source: "Source code",
    breadcrumbHome: "Urutau",
    date: (d) => new Date(`${d}T12:00:00Z`).toLocaleDateString("en-US", { day: "numeric", month: "short", year: "numeric" }),
  },
  pt: {
    home: "/pt/",
    features: "Funcionalidades",
    guides: "Guias",
    faq: "Perguntas",
    download: "Download",
    community: "Comunidade",
    support: "Apoie",
    skip: "Pular para o conteúdo",
    sections: "Seções",
    language: "Idioma",
    read: (min) => `${min} min de leitura`,
    updated: "Atualizado em",
    ctaTitle: "Experimente com os seus dados",
    ctaText:
      "O Urutau é gratuito e de código aberto, para macOS, Windows e Linux. Roda inteiro no seu computador: sem conta, sem servidor, e nunca pede chave privada.",
    ctaButton: "Baixar o Urutau",
    more: "Mais guias",
    compareTitle: "Comparativos",
    compareLead: "O Urutau ao lado de outros apps de portfólio: o que cada um faz melhor e quando escolher.",
    indexTitle: "Guias",
    indexLead:
      "Guias práticos para acompanhar um portfólio cripto e posições na Aave V3: lucro real, health factor e privacidade, além de comparativos com outros apps.",
    indexDescription:
      "Guias práticos para acompanhar um portfólio cripto e posições na Aave V3: lucro real em posições alavancadas, health factor, privacidade e comparativos com rotki, CoinStats, DeBank e Delta.",
    license: "Software livre sob a licença AGPL-3.0-or-later.",
    source: "Código-fonte",
    breadcrumbHome: "Urutau",
    date: (d) => new Date(`${d}T12:00:00Z`).toLocaleDateString("pt-BR", { day: "numeric", month: "short", year: "numeric" }),
  },
};

const GH_ICON =
  '<svg viewBox="0 0 16 16" width="20" height="20" aria-hidden="true"><path fill="currentColor" d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27.68 0 1.36.09 2 .27 1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.013 8.013 0 0 0 16 8c0-4.42-3.58-8-8-8Z"/></svg>';

/**
 * Shared shell of the guide pages: head, top bar, footer. `alt` is the path of the other language,
 * or null for a page in one language only (the switch then leads to the other home page).
 */
function shell({ lang, path, alt, title, description, ld, body, ogType = "article" }) {
  const t = T[lang];
  const pt = lang === "pt";
  const enPath = pt ? (alt ?? "") : path;
  const ptPath = pt ? path : (alt ?? "pt/");
  const alternates =
    alt === null
      ? `<link rel="alternate" hreflang="${pt ? "pt-BR" : "en"}" href="${SITE}${path}" />`
      : `<link rel="alternate" hreflang="en" href="${SITE}${enPath}" />
    <link rel="alternate" hreflang="pt-BR" href="${SITE}${ptPath}" />
    <link rel="alternate" hreflang="x-default" href="${SITE}${enPath}" />`;
  return `<!DOCTYPE html>
${GENERATED}
<html lang="${pt ? "pt-BR" : "en"}">
  <head>
    <meta charset="utf-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1" />
    <meta name="color-scheme" content="light dark" />
    <title>${esc(title)} · Urutau</title>
    <meta name="description" content="${esc(description)}" />
    <meta name="robots" content="${ROBOTS}" />
    <link rel="canonical" href="${SITE}${path}" />
    <link rel="alternate" type="text/plain" title="llms.txt" href="${SITE}llms.txt" />
    ${alternates}
    <meta property="og:type" content="${ogType}" />
    <meta property="og:site_name" content="Urutau Ledger &amp; DeFi" />
    <meta property="og:url" content="${SITE}${path}" />
    <meta property="og:locale" content="${pt ? "pt_BR" : "en_US"}" />
    <meta property="og:title" content="${esc(title)}" />
    <meta property="og:description" content="${esc(description)}" />
    <meta property="og:image" content="${SITE}og.png" />
    <meta name="twitter:card" content="summary_large_image" />
    <link rel="icon" href="/icon.png" />
    <link rel="apple-touch-icon" href="/icon.png" />
    <link rel="stylesheet" href="/style.css" />
    ${ldScript(ld)}
  </head>
  <body class="doc">
    <a class="skip" href="#main">${t.skip}</a>
    <header class="top">
      <div class="wrap nav">
        <a class="brand" href="${t.home}" aria-label="Urutau Ledger &amp; DeFi">
          <img src="/icon.png" alt="" width="36" height="36" />
          <span><strong>Urutau</strong> <span class="brand-sub">Ledger &amp; DeFi</span></span>
        </a>
        <nav class="links" aria-label="${t.sections}">
          <a href="${t.home}#features">${t.features}</a>
          <a href="/${guidesIndexPath(lang)}">${t.guides}</a>
          <a href="${t.home}#faq">${t.faq}</a>
          <a href="${t.home}#download">${t.download}</a>
          <a href="/${communityPath(lang)}">${t.community}</a>
          <a class="heart" href="${t.home}#support">♥ ${t.support}</a>
        </nav>
        <div class="top-right">
          <div class="lang-switch" role="group" aria-label="${t.language}">
            <a href="/${enPath}" hreflang="en" lang="en" title="English"${pt ? "" : ' aria-current="true"'}>EN</a>
            <a href="/${ptPath}" hreflang="pt-BR" lang="pt-BR" title="Português"${pt ? ' aria-current="true"' : ""}>PT</a>
          </div>
          <a class="gh" href="${REPO}" aria-label="GitHub">
            ${GH_ICON}
          </a>
        </div>
      </div>
    </header>

    <main id="main">
${body}
    </main>

    <footer class="foot">
      <div class="wrap foot-row">
        <span>${t.license}</span>
        <a href="/${guidesIndexPath(lang)}">${t.guides}</a>
        <a href="/${communityPath(lang)}">${t.community}</a>
        <a href="${t.home}#support">${t.support}</a>
        <a href="${REPO}">${t.source}</a>
      </div>
    </footer>
  </body>
</html>
`;
}

function readingMinutes(html) {
  return Math.max(1, Math.round(strip(html).split(" ").length / 200));
}

function guidePage(g) {
  const t = T[g.lang];
  const other = guide(g.lang === "pt" ? "en" : "pt", g.id);
  // Same kind first: a reader of a comparison most likely wants the other ones.
  const others = GUIDES[g.lang].filter((x) => x.id !== g.id);
  const related = [...others.filter((x) => isCompare(x) === isCompare(g)), ...others.filter((x) => isCompare(x) !== isCompare(g))];
  const path = guidePath(g);
  const ld = {
    "@context": "https://schema.org",
    "@graph": [
      {
        "@type": "Article",
        headline: g.title,
        description: g.description,
        inLanguage: g.lang === "pt" ? "pt-BR" : "en",
        datePublished: g.date,
        dateModified: g.updated || g.date,
        mainEntityOfPage: `${SITE}${path}`,
        image: `${SITE}og.png`,
        author: { "@type": "Organization", name: "Urutau Ledger & DeFi", url: SITE },
        publisher: { "@type": "Organization", name: "Urutau Ledger & DeFi", url: SITE, logo: `${SITE}icon.png` },
      },
      {
        "@type": "BreadcrumbList",
        itemListElement: [
          { "@type": "ListItem", position: 1, name: "Urutau", item: `${SITE}${g.lang === "pt" ? "pt/" : ""}` },
          { "@type": "ListItem", position: 2, name: t.indexTitle, item: `${SITE}${guidesIndexPath(g.lang)}` },
          { "@type": "ListItem", position: 3, name: g.title, item: `${SITE}${path}` },
        ],
      },
    ],
  };
  const body = `      <article class="article wrap-narrow">
        <nav class="crumbs" aria-label="Breadcrumb"><a href="${t.home}">Urutau</a> › <a href="/${guidesIndexPath(g.lang)}">${t.indexTitle}</a></nav>
        <h1>${g.title}</h1>
        <p class="article-lead">${g.description}</p>
        <p class="article-meta">${t.updated} <time datetime="${g.updated || g.date}">${t.date(g.updated || g.date)}</time> · ${t.read(readingMinutes(g.body))}</p>
        <div class="prose">
${g.body}
        </div>
        <aside class="cta-box">
          <img src="/icon.png" alt="" width="56" height="56" />
          <div>
            <h2>${t.ctaTitle}</h2>
            <p>${t.ctaText}</p>
          </div>
          <a class="btn main" href="${t.home}#download">${t.ctaButton}</a>
        </aside>
        <section class="related">
          <h2>${t.more}</h2>
          <ul>
${related.map((r) => `            <li><a href="/${guidePath(r)}">${r.title}</a><span>${r.description}</span></li>`).join("\n")}
          </ul>
        </section>
      </article>`;
  return shell({ lang: g.lang, path, alt: guidePath(other), title: g.title, description: g.description, ld, body });
}

function guidesIndex(lang) {
  const t = T[lang];
  const cards = (gs, tag) =>
    gs
      .map(
        (g) => `          <a class="guide-card" href="/${guidePath(g)}">
            <${tag}>${g.title}</${tag}>
            <p>${g.description}</p>
            <span class="more">${t.read(readingMinutes(g.body))} →</span>
          </a>`,
      )
      .join("\n");
  const path = guidesIndexPath(lang);
  const ld = {
    "@context": "https://schema.org",
    "@type": "CollectionPage",
    name: t.indexTitle,
    description: t.indexDescription,
    url: `${SITE}${path}`,
    inLanguage: lang === "pt" ? "pt-BR" : "en",
    hasPart: GUIDES[lang].map((g) => ({ "@type": "Article", headline: g.title, url: `${SITE}${guidePath(g)}` })),
  };
  const body = `      <section class="article wrap-narrow">
        <nav class="crumbs" aria-label="Breadcrumb"><a href="${t.home}">Urutau</a></nav>
        <h1>${t.indexTitle}</h1>
        <p class="article-lead">${t.indexLead}</p>
        <div class="guide-list">
${cards(GUIDES[lang].filter((g) => !isCompare(g)), "h2")}
        </div>
        <h2 class="guide-group" id="compare">${t.compareTitle}</h2>
        <p class="article-lead">${t.compareLead}</p>
        <div class="guide-list">
${cards(GUIDES[lang].filter(isCompare), "h3")}
        </div>
      </section>`;
  return shell({
    lang,
    path,
    alt: guidesIndexPath(lang === "pt" ? "en" : "pt"),
    title: t.indexTitle,
    description: t.indexDescription,
    ld,
    body,
    ogType: "website",
  });
}

// ---------- community ----------

const ICON_BUG =
  '<svg viewBox="0 0 24 24" width="56" height="56" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8 2l1.9 1.9M16 2l-1.9 1.9M9 7.1V6a3 3 0 1 1 6 0v1.1"/><path d="M12 20c-3.3 0-6-2.7-6-6v-3a4 4 0 0 1 4-4h4a4 4 0 0 1 4 4v3c0 3.3-2.7 6-6 6z"/><path d="M12 20v-9M6.5 9C4.6 8.8 3 7.1 3 5M6 13H2M3 21c0-2.1 1.7-3.9 3.8-4M20.97 5c0 2.1-1.6 3.8-3.5 4M22 13h-4M17.2 17c2.1.1 3.8 1.9 3.8 4"/></svg>';
const ICON_IDEA =
  '<svg viewBox="0 0 24 24" width="56" height="56" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M15 14c.2-1 .7-1.7 1.5-2.5 1-.9 1.5-2.2 1.5-3.5A6 6 0 0 0 6 8c0 1 .2 2.2 1.5 3.5.7.7 1.3 1.5 1.5 2.5"/><path d="M9 18h6M10 22h4"/></svg>';

const COMMUNITY = {
  en: {
    title: "Community",
    description: "Report a bug or suggest an idea for Urutau Ledger & DeFi, straight on GitHub.",
    lead: "Found something wrong or missing? Tell us on GitHub: every report and idea is read.",
    cards: [
      { href: `${REPO}/issues/new?template=bug_report.yml`, cls: "bug", icon: ICON_BUG, title: "Report a bug", text: "Something is not working as it should." },
      { href: `${REPO}/issues/new?template=feature_request.yml`, cls: "idea", icon: ICON_IDEA, title: "Suggest an idea", text: "A new feature or an improvement." },
    ],
    note: "Issues on GitHub are public: leave addresses, amounts and API keys out of screenshots and files.",
  },
  pt: {
    title: "Comunidade",
    description: "Reporte um bug ou sugira uma ideia para o Urutau Ledger & DeFi, direto no GitHub.",
    lead: "Achou algo errado ou sentiu falta de alguma coisa? Conte no GitHub: todo relato e toda ideia são lidos.",
    cards: [
      { href: `${REPO}/issues/new?template=bug_report.yml`, cls: "bug", icon: ICON_BUG, title: "Reportar um bug", text: "Algo não funciona como deveria." },
      { href: `${REPO}/issues/new?template=feature_request.yml`, cls: "idea", icon: ICON_IDEA, title: "Sugerir uma ideia", text: "Uma nova funcionalidade ou melhoria." },
    ],
    note: "As issues no GitHub são públicas: não deixe endereços, valores e chaves de API nas capturas de tela e arquivos.",
  },
};

function communityPage(lang) {
  const t = T[lang];
  const c = COMMUNITY[lang];
  const path = communityPath(lang);
  const ld = {
    "@context": "https://schema.org",
    "@type": "WebPage",
    name: c.title,
    description: c.description,
    url: `${SITE}${path}`,
    inLanguage: lang === "pt" ? "pt-BR" : "en",
  };
  const body = `      <section class="community wrap-narrow">
        <h1>${c.title}</h1>
        <p class="article-lead">${c.lead}</p>
        <div class="community-tiles">
${c.cards
  .map(
    (k) => `          <a class="community-tile ${k.cls}" href="${esc(k.href)}" rel="noopener">
            <span class="community-icon">${k.icon}</span>
            <strong>${k.title}</strong>
            <span>${k.text}</span>
          </a>`,
  )
  .join("\n")}
        </div>
        <p class="community-note">${c.note}</p>
      </section>`;
  return shell({
    lang,
    path,
    alt: communityPath(lang === "pt" ? "en" : "pt"),
    title: c.title,
    description: c.description,
    ld,
    body,
    ogType: "website",
  });
}

// ---------- one-language pages ----------

const PAGES = readdirSync(new URL("site-src/pages/", root))
  .filter((f) => f.endsWith(".html"))
  .sort()
  .map((f) => {
    const src = read(`site-src/pages/${f}`);
    const m = src.match(/^<!--\s*(\{[\s\S]*?\})\s*-->\n/);
    if (!m) throw new Error(`page ${f}: missing JSON header`);
    const meta = JSON.parse(m[1]);
    for (const k of ["slug", "lang", "title", "description", "date"]) {
      if (!meta[k]) throw new Error(`page ${f}: missing "${k}"`);
    }
    if (!/^[a-z0-9/-]+\/$/.test(meta.slug)) throw new Error(`page ${f}: slug must be a path ending in /`);
    return { ...meta, body: src.slice(m[0].length).trim() };
  });

function onePage(pg) {
  const t = T[pg.lang];
  const ld = {
    "@context": "https://schema.org",
    "@graph": [
      {
        "@type": "Article",
        headline: pg.title,
        description: pg.description,
        inLanguage: pg.lang === "pt" ? "pt-BR" : "en",
        datePublished: pg.date,
        dateModified: pg.updated || pg.date,
        mainEntityOfPage: `${SITE}${pg.slug}`,
        image: `${SITE}og.png`,
        author: { "@type": "Organization", name: "Urutau Ledger & DeFi", url: SITE },
        publisher: { "@type": "Organization", name: "Urutau Ledger & DeFi", url: SITE, logo: `${SITE}icon.png` },
      },
      {
        "@type": "BreadcrumbList",
        itemListElement: [
          { "@type": "ListItem", position: 1, name: "Urutau", item: `${SITE}${pg.lang === "pt" ? "pt/" : ""}` },
          { "@type": "ListItem", position: 2, name: pg.title, item: `${SITE}${pg.slug}` },
        ],
      },
    ],
  };
  const body = `      <article class="article wrap-narrow">
        <nav class="crumbs" aria-label="Breadcrumb"><a href="${t.home}">Urutau</a></nav>
        <h1>${pg.title}</h1>
        <p class="article-lead">${pg.description}</p>
        <p class="article-meta">${t.updated} <time datetime="${pg.updated || pg.date}">${t.date(pg.updated || pg.date)}</time> · ${t.read(readingMinutes(pg.body))}</p>
        <div class="prose">
${pg.body}
        </div>
        <aside class="cta-box">
          <img src="/icon.png" alt="" width="56" height="56" />
          <div>
            <h2>${t.ctaTitle}</h2>
            <p>${t.ctaText}</p>
          </div>
          <a class="btn main" href="${t.home}#download">${t.ctaButton}</a>
        </aside>
      </article>`;
  return shell({ lang: pg.lang, path: pg.slug, alt: null, title: pg.title, description: pg.description, ld, body });
}

// ---------- sitemap and llms.txt ----------

function sitemap() {
  const pairs = [
    ["", "pt/"],
    [guidesIndexPath("en"), guidesIndexPath("pt")],
    [communityPath("en"), communityPath("pt")],
    ...ORDER.map((id) => [guidePath(guide("en", id)), guidePath(guide("pt", id))]),
  ];
  const newest = (gs) => gs.map((g) => g.updated || g.date).sort().at(-1);
  const lastmod = (p) => {
    const g = [...GUIDES.en, ...GUIDES.pt].find((x) => guidePath(x) === p);
    const lang = ["en", "pt"].find((l) => guidesIndexPath(l) === p);
    const d = g ? g.updated || g.date : lang ? newest(GUIDES[lang]) : null;
    return d ? `\n    <lastmod>${d}</lastmod>` : "";
  };
  const entry = (loc, en, pt) => `  <url>
    <loc>${SITE}${loc}</loc>${lastmod(loc)}
    <xhtml:link rel="alternate" hreflang="en" href="${SITE}${en}" />
    <xhtml:link rel="alternate" hreflang="pt-BR" href="${SITE}${pt}" />
    <xhtml:link rel="alternate" hreflang="x-default" href="${SITE}${en}" />
  </url>`;
  const single = (pg) => `  <url>
    <loc>${SITE}${pg.slug}</loc>
    <lastmod>${pg.updated || pg.date}</lastmod>
  </url>`;
  return `<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9" xmlns:xhtml="http://www.w3.org/1999/xhtml">
${pairs.flatMap(([en, pt]) => [entry(en, en, pt), entry(pt, en, pt)]).join("\n")}
${PAGES.map(single).join("\n")}
  <url>
    <loc>${SITE}llms.txt</loc>
  </url>
  <url>
    <loc>${SITE}llms-full.txt</loc>
  </url>
</urlset>
`;
}

const llmsList = (ids) => ids.map((id) => {
  const en = guide("en", id);
  const pt = guide("pt", id);
  return `- [${en.title}](${SITE}${guidePath(en)}): ${en.description} ([Português](${SITE}${guidePath(pt)}))`;
}).join("\n");
const llmsGuides = llmsList(ORDER.filter((id) => !isCompare(guide("en", id))));
const llmsCompare = llmsList(ORDER.filter((id) => isCompare(guide("en", id))));

const llmsFaq = FAQ.map((f) => `- **${strip(f.q.en)}** ${strip(f.a.en)}`).join("\n");

const fromTemplate = (p) =>
  read(p)
    .replaceAll("{{SITE}}", SITE)
    .replaceAll("{{REPO}}", REPO)
    .replaceAll("{{GUIDES}}", llmsGuides)
    .replaceAll("{{COMPARISONS}}", llmsCompare)
    .replaceAll("{{FAQ}}", llmsFaq);

/** The guides' HTML as Markdown: headings, paragraphs, lists, tables, bold and links. */
function htmlToMd(html) {
  const inline = (s) =>
    s
      .replace(/<a\s[^>]*href="([^"]+)"[^>]*>([\s\S]*?)<\/a>/g, (_, h, t) => `[${inline(t)}](${h.startsWith("/") ? SITE + h.slice(1) : h})`)
      .replace(/<(strong|b)>([\s\S]*?)<\/\1>/g, "**$2**")
      .replace(/<em>([\s\S]*?)<\/em>/g, "*$1*")
      .replace(/<br\s*\/?>/g, " ")
      .replace(/<[^>]+>/g, "")
      .replace(/&nbsp;/g, " ")
      .replace(/&amp;/g, "&")
      .replace(/&lt;/g, "<")
      .replace(/&gt;/g, ">")
      .replace(/&quot;/g, '"')
      .replace(/\s+/g, " ")
      .trim();
  const cells = (row) => [...row.matchAll(/<t[hd][^>]*>([\s\S]*?)<\/t[hd]>/g)].map((c) => inline(c[1]).replace(/\|/g, "\\|"));
  return html
    .replace(/<table[\s\S]*?<\/table>/g, (t) => {
      const rows = [...t.matchAll(/<tr[^>]*>([\s\S]*?)<\/tr>/g)].map((r) => cells(r[1]));
      if (!rows.length) return "";
      const head = `| ${rows[0].join(" | ")} |\n|${rows[0].map(() => " --- ").join("|")}|`;
      return `\n\n${[head, ...rows.slice(1).map((r) => `| ${r.join(" | ")} |`)].join("\n")}\n\n`;
    })
    .replace(/<h([2-4])[^>]*>([\s\S]*?)<\/h\1>/g, (_, n, t) => `\n\n${"#".repeat(Number(n) + 1)} ${inline(t)}\n\n`)
    .replace(/<ol[^>]*>([\s\S]*?)<\/ol>/g, (_, l) => {
      let i = 0;
      return `\n\n${[...l.matchAll(/<li[^>]*>([\s\S]*?)<\/li>/g)].map((m) => `${++i}. ${inline(m[1])}`).join("\n")}\n\n`;
    })
    .replace(/<ul[^>]*>([\s\S]*?)<\/ul>/g, (_, l) => `\n\n${[...l.matchAll(/<li[^>]*>([\s\S]*?)<\/li>/g)].map((m) => `- ${inline(m[1])}`).join("\n")}\n\n`)
    .replace(/<p[^>]*>([\s\S]*?)<\/p>/g, (_, t) => `\n\n${inline(t)}\n\n`)
    .replace(/<div[^>]*>|<\/div>/g, "\n")
    .split("\n")
    .map((l) => (/^(\||#|-|\d+\.)/.test(l.trim()) ? l.trim() : inline(l)))
    .join("\n")
    .replace(/\n{3,}/g, "\n\n")
    .trim();
}

function llmsFull() {
  const faq = (lang) =>
    FAQ.map((f) => `### ${strip(f.q[lang])}\n\n${strip(f.a[lang])}`).join("\n\n");
  const doc = (title, url, lang, date, description, body) =>
    `## ${title}\n\nURL: ${url}\nLanguage: ${lang === "pt" ? "Portuguese (pt-BR)" : "English"} · Updated: ${date}\n\n> ${description}\n\n${htmlToMd(body)}`;
  const guides = ["en", "pt"].flatMap((lang) =>
    ORDER.map((id) => {
      const g = guide(lang, id);
      return doc(g.title, `${SITE}${guidePath(g)}`, lang, g.updated || g.date, g.description, g.body);
    }),
  );
  const pages = PAGES.map((pg) => doc(pg.title, `${SITE}${pg.slug}`, pg.lang, pg.updated || pg.date, pg.description, pg.body));
  return [
    fromTemplate("site-src/llms.txt").trim(),
    `# Frequently asked questions\n\n${faq("en")}`,
    `# Perguntas frequentes\n\n${faq("pt")}`,
    `# Guides and pages (full text)\n\n${[...guides, ...pages].join("\n\n---\n\n")}`,
  ].join("\n\n---\n\n") + "\n";
}

// ---------- output ----------

const { dict, count } = render("en");
const out = {
  "site/index.html": landing("en"),
  "site/pt/index.html": landing("pt"),
  "site/i18n.js":
    "// Generated by scripts/build-site.mjs from site-src/index.template.html. Do not edit.\n" +
    `window.URUTAU_I18N = ${JSON.stringify(dict, null, 1)};\n`,
  [`site/${guidesIndexPath("en")}index.html`]: guidesIndex("en"),
  [`site/${guidesIndexPath("pt")}index.html`]: guidesIndex("pt"),
  [`site/${communityPath("en")}index.html`]: communityPage("en"),
  [`site/${communityPath("pt")}index.html`]: communityPage("pt"),
  ...Object.fromEntries(PAGES.map((pg) => [`site/${pg.slug}index.html`, onePage(pg)])),
  ...Object.fromEntries([...GUIDES.en, ...GUIDES.pt].map((g) => [`site/${guidePath(g)}index.html`, guidePage(g)])),
  "site/robots.txt": fromTemplate("site-src/robots.txt"),
  "site/sitemap.xml": sitemap(),
  "site/llms.txt": fromTemplate("site-src/llms.txt"),
  "site/llms-full.txt": llmsFull(),
};

// ---------- cache busting ----------

const hash = (buf) => createHash("sha256").update(buf).digest("hex").slice(0, 10);
const ASSET_HASH = {
  "style.css": hash(readFileSync(new URL("site/style.css", root))),
  "app.js": hash(readFileSync(new URL("site/app.js", root))),
  "i18n.js": hash(out["site/i18n.js"]),
  "icon.png": hash(readFileSync(new URL("site/icon.png", root))),
};
const ASSET_REF = /((?:href|src)="(?:\.\.\/|\/)*)(style\.css|app\.js|i18n\.js|icon\.png)"/g;
for (const p of Object.keys(out)) {
  if (p.endsWith(".html")) out[p] = out[p].replace(ASSET_REF, (_, pre, name) => `${pre}${name}?v=${ASSET_HASH[name]}"`);
}

if (process.argv.includes("--check")) {
  const stale = Object.entries(out).filter(([p, c]) => {
    const u = new URL(p, root);
    return !existsSync(u) || readFileSync(u, "utf8") !== c;
  });
  if (stale.length) {
    console.error(`out of date: ${stale.map(([p]) => p).join(", ")} (run npm run site:build)`);
    process.exit(1);
  }
} else {
  for (const [p, c] of Object.entries(out)) {
    const file = fileURLToPath(new URL(p, root));
    mkdirSync(dirname(file), { recursive: true });
    writeFileSync(file, c);
  }
  console.log(`site: ${count} landing texts, ${GUIDES.en.length} guides, ${Object.keys(out).length} files`);
}
