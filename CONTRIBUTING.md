# Contributing to Urutau

Glad you made it here! Urutau is free software, and every bug report, translation, test on another
system or line of code helps people look after their own money without handing their data to third
parties.

This guide explains how the project is organized, how to run and test it locally and how to send
your contribution.

## Ways to help

- **Report a bug:** open a [bug report](https://github.com/jdcarvalho/urutau-ledger-defi/issues/new?template=bug_report.yml);
  the form asks for your operating system, the app version (Preferences › About), what you did,
  what you expected and what happened. **Never paste your JSON backup, addresses or real balances**: use
  sample values.
- **Suggest an idea:** open a [feature request](https://github.com/jdcarvalho/urutau-ledger-defi/issues/new?template=feature_request.yml)
  describing the problem you want to solve before the solution.
  That helps us find the best path together.
- **Test on other systems:** the app is developed mostly on macOS. Testing on Windows and on Linux
  distributions is very valuable.
- **Translate:** translations live in `ui/src/locales/` (`en.ts` and `pt-BR.ts`). A new language
  is a new file with the same keys; TypeScript tells you if any is missing.
- **Write code:** look for open issues or propose your own. For larger changes, open an issue
  first so we can agree on the approach.

## How the project is organized

The app is built with [Tauri 2](https://tauri.app): the core in Rust and the interface in React
with TypeScript.

```
crates/core    domain and pure calculations: average cost, P&L, cash target, own capital, allocation
crates/store   SQLite: migrations and repositories
crates/quotes  quotes: CoinGecko, CoinMarketCap, Binance fallback, cache and backoff
crates/defi    Aave V3: GraphQL API (AaveKit), on-chain RPC fallback and ENS
crates/io      JSON export and import, JSON Schema and backups
src-tauri      desktop app: commands, tray, menu, scheduler, lock and key vault
ui             interface: React, TypeScript, Vite, TanStack Table, ECharts, KLineChart and i18next
schema         JSON Schema of the backup file (portfolio.schema.json)
site           website published on GitHub Pages (generated: see below)
site-src       website sources: landing template, FAQ, guides, English and Portuguese side by side
```

A few principles that guide the code:

- **Data stays on the user's computer.** No telemetry, accounts or servers of our own. External
  calls send the minimum: coin IDs for quotes and the public address for Aave.
- **Read-only on the blockchain.** The app never asks for a private key, a seed phrase or a wallet
  connection.
- **Calculations in Rust, with tests.** Money uses exact decimals (never floating point), and the
  business logic lives in `crates/core`, with no UI dependency.
- **Shared types.** The TypeScript types in `ui/src/bindings` are generated from Rust with `ts-rs`
  (`cargo test -p portfolio-core`); do not edit those files by hand.

## Setting up

Requirements: stable Rust, Node LTS and the
[Tauri system dependencies](https://tauri.app/start/prerequisites/) for your system.

```bash
git clone https://github.com/jdcarvalho/urutau-ledger-defi.git
cd urutau-ledger-defi
npm install && npm --prefix ui install

npm run dev              # desktop app with hot reload
npm --prefix ui run dev  # just the interface in the browser, with a mock backend and sample data
```

The interface in the browser is the fastest way to work on screens: it uses sample data
(`ui/src/mock/`) and never touches your real database.

## Tests and quality

Before sending, run everything at once:

```bash
npm run check   # rustfmt, clippy, eslint, tsc, Rust tests and interface tests
```

Or piece by piece:

```bash
npm test        # cargo test --workspace + vitest
npm run lint    # fmt, clippy -D warnings, eslint
npm run build   # installers for the current platform
```

Tests that hit the real network (Aave, CoinGecko, Binance) are marked `#[ignore]`:

```bash
cargo test -p portfolio-quotes -- --ignored
URUTAU_LIVE_AAVE_ADDRESS=0x… cargo test -p portfolio-defi -- --ignored
```

The live Aave test uses the address you pass in `URUTAU_LIVE_AAVE_ADDRESS` (any account with an
Aave V3 position on Ethereum). The fixtures in `crates/defi/tests/fixtures/` are real API responses
with the address, hashes, dates and amounts replaced by fictitious data; keep them that way when
updating them.

End-to-end tests (WebdriverIO + tauri-driver) run on Linux and Windows:
`npm --prefix ui run e2e`. tauri-driver does not work on macOS.

## Sending your contribution

1. Fork the repository and create a branch from `main` (`feat/...`, `fix/...`, `docs/...`).
2. Make small commits with clear messages, in the `feat: ...`, `fix: ...`, `docs: ...` style.
3. Include tests for behavior changes, especially in calculations.
4. New interface texts must exist in both `en.ts` and `pt-BR.ts`.
5. Run `npm run check` and open the pull request explaining what and why. Screenshots help a lot
   with visual changes.
6. Record the change under **[Unreleased]** in `CHANGELOG.md`.

Don't worry about getting everything right the first time: we review it together.

## Versions and releases

The project follows [SemVer](https://semver.org/) and the
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) format. The version lives in `Cargo.toml`
(`[workspace.package]`) and is updated with `npm run version:bump -- patch|minor|major`.

Releases are manual, done by the maintainers:

1. Bump the version, review `CHANGELOG.md`, commit and tag `vX.Y.Z`.
2. Actions › Release › Run workflow, picking **the tag**. The workflow checks the tag against
   `Cargo.toml`, uses the version's CHANGELOG section as the release text and builds the
   installers: universal `.dmg` (macOS), `.exe` and `.msi` (Windows), `.AppImage` and `.deb`
   (Linux).
3. The release is created as a draft; once checked, it is published.

The [download page](https://urutau.xyz/) (`site/`) reads the releases
from the GitHub API and is published by the "Download page" workflow when `site/` changes.
Edit the landing texts in `site-src/index.template.html`, where each one is written as
`⟦English⟧⟦Português⟧`, the questions in `site-src/faq.json`, and the guides in
`site-src/guides/en/` and `site-src/guides/pt/` (one HTML file per guide, starting with a JSON
header; the same `id` pairs the two languages). Then run `npm run site:build`. It generates the
English page (`site/index.html`), the Portuguese one (`site/pt/index.html`), the guides
(`site/guides/`, `site/pt/guias/`), all already rendered so search engines and agents read them
without JavaScript, plus `site/i18n.js`, `sitemap.xml`, `robots.txt` and `llms.txt`. The donation
addresses and QR codes come from `ui/src/donations.ts`, so the build needs `npm --prefix ui install`. The public address lives in one constant,
`SITE`, in `scripts/build-site.mjs`. `npm run check` fails if the generated files are out of date.
The link preview image `site/og.png` comes from `site-src/og.html` (see the comment there).

Optional secrets for the release workflow (without them, the release still ships):

| Secret | Purpose | Without it |
| --- | --- | --- |
| `TAURI_SIGNING_PRIVATE_KEY`, `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | Signing the updater packages (`npx tauri signer generate`); the public key goes in `plugins.updater.pubkey` | Release without automatic updates |
| `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`, `APPLE_SIGNING_IDENTITY`, `APPLE_ID`, `APPLE_PASSWORD`, `APPLE_TEAM_ID` | Developer ID signing and notarization on macOS | Ad hoc signature |
| `WINDOWS_CERTIFICATE`, `WINDOWS_CERTIFICATE_PASSWORD`, `WINDOWS_CERTIFICATE_THUMBPRINT` | Signing the MSI and NSIS installers | SmartScreen warning |

## License of contributions

Urutau is licensed under [AGPL-3.0-or-later](LICENSE). By sending a contribution, you agree that
it is distributed under the same license.

Thank you for helping build Urutau!
