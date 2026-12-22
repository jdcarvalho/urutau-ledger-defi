// Download page: download buttons for the latest GitHub release; older versions are a link to GitHub.
// Data comes straight from the public GitHub API, so a new release shows up without redeploying.
"use strict";

const REPO = "jdcarvalho/urutau-ledger-defi";
const API = `https://api.github.com/repos/${REPO}/releases?per_page=100`;
const RELEASES_URL = `https://github.com/${REPO}/releases`;
const CACHE_KEY = "urutau-releases";
const CACHE_MS = 10 * 60 * 1000;

// Static texts in both languages, generated from site-src/index.template.html by
// scripts/build-site.mjs. The page itself is already rendered in one of them: / in English and
// /pt/ in Portuguese, so search engines and agents read it without running this script.
const STATIC = window.URUTAU_I18N || { en: {}, pt: {} };
const PAGE_LANG = document.documentElement.lang.startsWith("pt") ? "pt" : "en";

const DYN = {
  pt: {
    download: "Baixar para",
    latestOf: (v, d) => `Versão ${v} · ${d}`,
    otherOs: "Outros sistemas:",
    allOs: "Escolha o sistema:",
    none: "A primeira versão está saindo do forno. Acompanhe no GitHub:",
    error: "Não foi possível carregar a lista agora. Veja as versões direto no GitHub:",
    onGithub: "Ver releases no GitHub",
    installer: "Instalador",
  },
  en: {
    download: "Download for",
    latestOf: (v, d) => `Version ${v} · ${d}`,
    otherOs: "Other systems:",
    allOs: "Choose your system:",
    none: "The first version is almost out of the oven. Follow it on GitHub:",
    error: "Could not load the list right now. See the versions on GitHub:",
    onGithub: "See releases on GitHub",
    installer: "installer",
  },
};

const LANG_KEY = "urutau-lang";
// The choice is also a cookie on urutau.xyz and its subdomains, so pay.urutau.xyz opens in the
// same language (localStorage stays on one origin). Elsewhere (GitHub Pages) the cookie is skipped.
const SHARED_DOMAIN = "urutau.xyz";
function sharedLang() {
  const m = document.cookie.match(/(?:^|; )urutau-lang=(pt|en)(?:;|$)/);
  return m ? m[1] : null;
}
function shareLang(l) {
  const h = location.hostname;
  if (h !== SHARED_DOMAIN && !h.endsWith("." + SHARED_DOMAIN)) return;
  document.cookie = `urutau-lang=${l}; domain=${SHARED_DOMAIN}; path=/; max-age=31536000; SameSite=Lax; Secure`;
}
// /pt/ is Portuguese and / English, unless the link says ?lang=. On /, the visitor's last choice
// wins, made here or on pay.urutau.xyz (old ?lang=pt links keep working).
function initialLang() {
  const q = new URLSearchParams(location.search).get("lang");
  if (q === "pt" || q === "en") return q;
  if (PAGE_LANG === "pt") return "pt";
  const shared = sharedLang();
  if (shared) return shared;
  try {
    const saved = localStorage.getItem(LANG_KEY);
    if (saved === "pt" || saved === "en") return saved;
  } catch {
    /* storage disabled */
  }
  return "en";
}

// Site root, from either page: ".../" or ".../pt/".
const BASE = location.pathname.replace(/pt\/(index\.html)?$/, "").replace(/index\.html$/, "");

let lang = initialLang();
shareLang(lang);
let T = DYN[lang];

function applyStatic() {
  document.documentElement.lang = lang === "pt" ? "pt-BR" : "en";
  for (const el of document.querySelectorAll("[data-i18n]")) {
    const s = STATIC[lang][el.dataset.i18n];
    if (s != null) el.innerHTML = s;
  }
  for (const el of document.querySelectorAll("[data-i18n-attr]")) {
    const [attr, key] = el.dataset.i18nAttr.split(":");
    const s = STATIC[lang][key];
    if (s != null) el.setAttribute(attr, s);
  }
  for (const b of document.querySelectorAll(".lang-switch button")) {
    b.setAttribute("aria-pressed", String(b.dataset.lang === lang));
  }
}

const OS_NAME = { mac: "macOS", windows: "Windows", linux: "Linux" };
const OS_ORDER = ["mac", "windows", "linux"];

// Installer files only; updater bundles (.tar.gz, .sig) and latest.json are left out.
function classify(name) {
  const n = name.toLowerCase();
  if (n.endsWith(".sig") || n.endsWith(".json") || n.endsWith(".tar.gz") || n.endsWith(".zip")) return null;
  if (n.endsWith(".dmg"))
    return { os: "mac", rank: 0, label: lang === "pt" ? `${T.installer} .dmg` : `.dmg ${T.installer}`, hint: "Intel + Apple Silicon" };
  if (n.endsWith("-setup.exe") || n.endsWith(".exe"))
    return { os: "windows", rank: 0, label: lang === "pt" ? `${T.installer} .exe` : `.exe ${T.installer}`, hint: "x64" };
  if (n.endsWith(".msi")) return { os: "windows", rank: 1, label: ".msi", hint: "x64" };
  if (n.endsWith(".appimage")) return { os: "linux", rank: 0, label: "AppImage", hint: "x64" };
  if (n.endsWith(".deb")) return { os: "linux", rank: 1, label: ".deb", hint: "Debian/Ubuntu" };
  if (n.endsWith(".rpm")) return { os: "linux", rank: 2, label: ".rpm", hint: "Fedora/openSUSE" };
  return null;
}

function detectOs() {
  const p = (navigator.userAgentData?.platform || navigator.platform || navigator.userAgent || "").toLowerCase();
  const ua = navigator.userAgent.toLowerCase();
  if (/iphone|ipad|android/.test(ua)) return null;
  if (p.includes("mac")) return "mac";
  if (p.includes("win")) return "windows";
  if (p.includes("linux")) return "linux";
  return null;
}

const fmtDate = (iso) =>
  new Date(iso).toLocaleDateString(lang === "pt" ? "pt-BR" : "en-US", { day: "numeric", month: "short", year: "numeric" });
const fmtSize = (b) => `${(b / 1048576).toLocaleString(lang === "pt" ? "pt-BR" : "en-US", { maximumFractionDigits: 1 })} MB`;

function el(tag, attrs = {}, ...children) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (k === "class") e.className = v;
    else e.setAttribute(k, v);
  }
  for (const c of children) if (c != null) e.append(c);
  return e;
}

function filesByOs(release) {
  const map = { mac: [], windows: [], linux: [] };
  for (const a of release.assets || []) {
    const k = classify(a.name);
    if (k) map[k.os].push({ ...k, name: a.name, url: a.browser_download_url, size: a.size });
  }
  for (const os of OS_ORDER) map[os].sort((x, y) => x.rank - y.rank);
  return map;
}

function versionOf(r) {
  return (r.tag_name || r.name || "").replace(/^v/, "");
}

const PRIMARY = ["primary", "primary-end"];

function renderPrimary(releases, id) {
  const box = document.getElementById(id);
  box.replaceChildren();
  const latest = releases.find((r) => !r.prerelease) || releases[0];
  const files = filesByOs(latest);
  const mine = detectOs();
  box.append(el("p", { class: "ver muted" }, T.latestOf(versionOf(latest), fmtDate(latest.published_at))));

  const row = el("div", { class: "cta-row" });
  // main: the big button for the detected system; withOs: name the system when none was detected.
  const button = (f, { main = false, withOs = false } = {}) => {
    const title = main ? `${T.download} ${OS_NAME[f.os]}` : withOs ? `${OS_NAME[f.os]} — ${f.label}` : f.label;
    const sub = `${main ? `${f.label} · ` : ""}${f.hint} · ${fmtSize(f.size)}`;
    return el("a", { class: main ? "btn main" : "btn", href: f.url }, title, el("small", {}, sub));
  };

  if (mine && files[mine].length) {
    files[mine].forEach((f, i) => row.append(button(f, { main: i === 0 })));
    box.append(row);
    const others = OS_ORDER.filter((o) => o !== mine && files[o].length);
    if (others.length) {
      const p = el("p", { class: "other-os muted" }, `${T.otherOs} `);
      others.forEach((o, i) => {
        if (i) p.append(" · ");
        p.append(el("a", { href: files[o][0].url }, `${OS_NAME[o]} (${files[o][0].label})`));
      });
      box.append(p);
    }
  } else {
    box.append(el("p", { class: "muted", style: "margin:0 0 10px" }, T.allOs));
    for (const o of OS_ORDER) if (files[o].length) row.append(button(files[o][0], { withOs: true }));
    box.append(row);
  }
}

// Releases from the GitHub API, newest first.
let data = [];

// What the page shows now, so a language switch can render it again.
let view = "loading";

function showMessage(text) {
  for (const id of PRIMARY) {
    document
      .getElementById(id)
      .replaceChildren(
        el("p", { class: "muted msg" }, text),
        el("div", { class: "cta-row" }, el("a", { class: "btn main", href: RELEASES_URL }, T.onGithub)),
      );
  }
}

function render() {
  if (view === "data") {
    for (const id of PRIMARY) renderPrimary(data, id);
  } else if (view === "none") showMessage(T.none);
  else if (view === "error") showMessage(T.error);
}

function setLang(next) {
  if (next === lang) return;
  lang = next;
  T = DYN[lang];
  try {
    localStorage.setItem(LANG_KEY, lang);
  } catch {
    /* storage disabled */
  }
  shareLang(lang);
  // Same address as the static page for this language, so a reload or a shared link keeps it.
  const url = new URL(location.href);
  url.pathname = BASE + (lang === "pt" ? "pt/" : "");
  url.searchParams.delete("lang");
  history.replaceState(null, "", url);
  applyStatic();
  render();
}

async function load() {
  try {
    const cached = JSON.parse(sessionStorage.getItem(CACHE_KEY) || "null");
    if (cached && Date.now() - cached.at < CACHE_MS) return cached.list;
  } catch {
    /* ignore a broken cache */
  }
  const res = await fetch(API, { headers: { Accept: "application/vnd.github+json" } });
  if (!res.ok) throw new Error(`HTTP ${res.status}`);
  const list = (await res.json())
    .filter((r) => !r.draft && (r.assets || []).some((a) => classify(a.name)))
    .map((r) => ({
      tag_name: r.tag_name,
      name: r.name,
      prerelease: r.prerelease,
      published_at: r.published_at,
      assets: r.assets.map((a) => ({ name: a.name, size: a.size, browser_download_url: a.browser_download_url })),
    }));
  try {
    sessionStorage.setItem(CACHE_KEY, JSON.stringify({ at: Date.now(), list }));
  } catch {
    /* storage full or disabled */
  }
  return list;
}

for (const b of document.querySelectorAll(".lang-switch button")) {
  b.addEventListener("click", () => setLang(b.dataset.lang));
}

applyStatic();
load()
  .then((list) => {
    data = list;
    view = data.length ? "data" : "none";
    render();
  })
  .catch(() => {
    view = "error";
    render();
  });
