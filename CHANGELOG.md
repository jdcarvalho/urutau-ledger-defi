# Changelog

Format based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/); versions follow
[SemVer](https://semver.org/). The version lives in `Cargo.toml` (`[workspace.package]`) and is
updated with `npm run version:bump -- patch|minor|major`. Releases run from a `vX.Y.Z` tag.

## [Unreleased]

## [1.26.0] — 2027-01-02

### Added
- **Health factor notification**: the system warns you when an Aave market falls below the limit set
  in Preferences, even with the window hidden. It warns once, and again only if the distance to
  liquidation halves or if the position recovers and falls again. With the app locked, the
  notification shows neither the account nor the number.
  - With Urutau open, positions are read every 15 minutes even with auto-refresh off. It can be
    turned off in Preferences → DeFi.
  - A notice inside the app opens the position.

### Changed
- **Urutau Sync**: the whole donation now comes off the price of one year, instead of a fixed
  US$ 18 for donors. The invitation also mentions the phone.
- The notices above the Dashboard (health factor and new version) share one compact layout.

### Removed
- The notice suggesting to encrypt the database. The option stays in Preferences → Database.

### Fixed
- Empty space below the short fields in Preferences.

## [1.25.0] — 2027-01-01

### Added
- **Urutau Sync carries the Aave history**: the events read from Aave, and the wallet entries
  derived from them, now go in the encrypted sync. A new computer receives the history instead of
  only the classifications. Nothing read or classified on a computer is overwritten by it.
- **Link a phone or browser** (Preferences → Urutau Sync): a one-time QR code, or the same code typed,
  links a device that only reads your data in the web app. The device never receives the recovery
  key, and each one can be unlinked from the list. The option appears once the web app is open.

## [1.24.0] — 2026-12-29

### Added
- **Encrypted database** (optional, in Preferences → Database): encrypts the file that holds all
  your data, and the automatic backups with it. No password to create: the key is random and stays
  in the system vault. A **recovery key** opens the database and its backups on any computer.
  - An optional **password** takes the key out of the vault: the app asks for it when it opens.
  - When the key isn't available the app says so and asks for the recovery key. It never starts
    with an empty database in the place of yours.
  - Encrypted backups are restored from the list in Preferences. Urutau Sync is turned off on that
    computer by a restore, or the service would undo it.
  - Existing data needs nothing: after the update the database opens as before, and turning
    encryption on converts it in place, checking every value before the old file is deleted.
  - A notice, shown until dismissed, points to the option for those who already have data.
  - Earlier versions can't open an encrypted database: update every computer that uses the file.

### Fixed
- **Health factor** is now truncated to 2 decimals, like on Aave's site, instead of rounded: 1.479
  shows as 1.47, not 1.48. Applies to the Dashboard, the account screen, the leverage plan, the
  withdrawal simulator and the menu bar.

## [1.23.3] — 2026-12-27

### Added
- **Logarithmic scale** on the asset chart, beside the arithmetic one. It also works for coins worth
  fractions of a cent, and dragging a drawing on it keeps the shape. Each computer keeps its choice.
- **Copy and paste drawings** (⌘C / ⌘V, Ctrl+C / Ctrl+V or the buttons): the copy goes beside the
  original or, on another coin's chart, to the middle of the screen with the same shape.

## [1.23.2] — 2026-12-27

### Changed
- **Aave timeline in pages** of 50 transactions, with the buttons above and below the list.
- With the app open, new versions are looked for every 3 hours instead of 6.

### Fixed
- Every other automatic check for a new version reused the previous answer, so an app left open only
  asked GitHub about every 12 hours.

## [1.23.1] — 2026-12-27

### Added
- Website: comparisons with rotki, CoinStats, DeBank and Delta, in English and Portuguese, listed in
  the guides page, the FAQ, the sitemap and `llms.txt`.
- **Resizable sidebar**: drag its edge to change the width (double-click resets it). A button collapses
  it to larger icons, with the names as tooltips. Each computer keeps its own size.

### Changed
- Sidebar: **DeFi** now groups the accounts by protocol, with **Aave** as the first one and only the
  version (V3) beside each account.

### Fixed
- The Aave timeline and **New deposits** now list the latest transactions first.

## [1.23.0] — 2026-12-26

### Added
- **Candlestick chart** in the asset detail, drawn with
  [KLineChart](https://github.com/klinecharts/KLineChart) (Apache 2.0): 15m, 1h, 4h, 12h, 1D, 1W
  and 1M candles with open, high, low, close, volume and change under the cursor. Dragging loads
  older candles, scrolling zooms, and it can be switched to a line. Prices are in USD by default, with
  the base currency as an option (converted at today's rate). Coins without a USDT pair on Binance
  use CoinGecko, which has 30m, 4h and 4D candles for up to a year and no volume.
  Downloaded candles are kept for the session and only the latest ones are refreshed: every minute
  on Binance, and at once when the quotes are refreshed. On CoinGecko the current candle follows
  the coin's quote. A source that hits its rate limit is left alone until it allows requests again.
- **Chart indicators**: moving averages (MA and EMA), Bollinger Bands and parabolic SAR over the
  candles; volume, MACD, RSI, KDJ and OBV in panes below. RSI marks its overbought
  and oversold levels (70 and 30, adjustable). Periods are adjustable and the choices are
  remembered. Volume and averages are one click away. A window with search has them all,
  among them ATR, DMI/ADX, CCI, Williams %R, ROC and TRIX, and shows the ones on the chart, to
  adjust or remove; the ✕ beside each name on the chart also removes it.
- **Chart drawings**: trend line, ray, horizontal line, channel, rectangle, **Fibonacci
  retracement and projection**, brush and text. They can be moved, recolored, hidden and deleted,
  with undo and redo (⌘Z and ⇧⌘Z, or Ctrl+Z and Ctrl+Y),
  stick to the candle's prices with the magnet, and follow the coin across intervals and
  currencies. They are saved in the local database, not in the JSON export.
- **Properties of what is on the chart**: a double click on a drawing, on an indicator's line or in
  its pane opens a window with its colors, line width and style, and also the filling, Fibonacci
  levels, text, exact prices and dates of a drawing, or the periods of an indicator. Horizontal
  lines always show their price on the axis, clear of the current price and of each other.
- The asset chart opens in **full screen**.
- **Urutau Sync**: chart drawings and indicators travel between computers too, each
  drawing and each indicator on its own. Large amounts go in several batches, and what a newer
  version sends waits for the update instead of stopping the sync.
- **Urutau Sync is open for subscriptions**: the button in Preferences creates the account, shows the
  recovery key and leads to the payment page (US$ 22 a year, in crypto). The Dashboard invites who
  doesn't use it yet, with a button to its page and another to subscribe; closing it hides it for good.
- **Urutau Sync: delete the account** from Preferences, for every computer; what is on this one stays.
  If a subscription is renewed after its data was erased from the server (90 days after it ended),
  the computers send everything again by themselves.

### Fixed
- The asset chart no longer shows another coin that uses the same symbol on Binance: the last price
  must match the coin's quote.

### Changed
- **Transactions by year**: with transactions in more than one year, the asset screen now opens on
  the latest one; the other years and **All** are one click away.
- **Urutau Sync**: Preferences and the recovery key step now say plainly that encryption
  is what protects the data, that the key is created on the user's computer and never sent, and
  that Urutau can neither decrypt the data nor recover the key.

## [1.22.0] — 2026-12-22

### Added
- **Dashboard**: "All" becomes **Dashboard**, at the top of the sidebar above the wallets. Besides
  the summary, positions and allocation of every wallet, it lists each **Aave** market with its
  health factor (in red below the alert), leverage, drop to liquidation, price of the main
  collateral, liquidation price and net worth; clicking a line opens the account. The liquidation
  price assumes only the main collateral falls and the debt is in stablecoins.
- **Network icons for Aave accounts**: the sidebar, the account header and the Dashboard show the
  icon of each account's network (Ethereum, Base, Arbitrum, Polygon, Optimism), drawn in the app.
- **Refresh also syncs Aave**: the **Refresh** button fetches quotes and then syncs every Aave
  account, as the automatic refresh already did, so health factors and liquidation prices follow
  the new quotes.
- **Aave: fee on a supply from a wallet**: when a supply is marked as own capital coming from a
  wallet, an optional **left the wallet** field takes what actually left it (e.g. 0.0045 for a
  0.00448758 supply). The outflow recorded in that wallet is the supplied amount plus the
  difference as a fee in the same coin, so the wallet balance matches. Exported as `sourceAmount`.
- **Transactions by year and month**: the transactions list on the asset screen is split into
  month groups (with the count of each month) and, when there is more than one year, gets a year
  filter.
- **Urutau Sync (preview)**: Preferences shows the upcoming Urutau Sync, an optional paid service
  that keeps your data end-to-end encrypted and in sync across devices, with a recovery key
  instead of word lists. Subscriptions are not open yet.

### Changed
- **Aave: leverage card**: the figures (effective leverage, drop to liquidation, how much to repay
  to get back to the target, real leverage with the reserve) are shown as tiles with the detail
  below; the target and reserve fields sit underneath with their unit, and the method is folded
  into "How it's calculated".
- **Support Urutau**: the dialog no longer shows wallet addresses and QR codes; **Donate** opens the
  donation checkout at pay.urutau.xyz (crypto, from US$ 5), in the app's language.

### Fixed

- **Stablecoins at their market price**: USDC, USDT, DAI and the others are valued at their quote
  (and on Aave at the Chainlink price), so a depeg shows in the portfolio and in the health
  numbers. Parity with the dollar is only the fallback when there is no quote.
- **Aave: result per unit**: the BTC/ETH/USD cards share the whole row and long amounts (8
  decimals) no longer spill out of the card.

## [1.21.0] — 2026-12-20

### Added
- **Aave: leverage plan**: the position screen has a new **Leverage** card for markets with debt.
  It shows the effective leverage (collateral ÷ own equity) and the price drop left before
  liquidation. Set a **target leverage** to see how much debt to repay to get back to it and the
  health factor at the target; set a **stablecoin reserve** to see the real leverage counting that
  cash, the drop the reserve can absorb while keeping the target and the drop to liquidation after
  using all of it. The numbers follow what you type before saving, so it also works as a what-if.
  Target and reserve are kept per account and in the export file (`targetLeverage`,
  `reserveUsd`).
- **Income tax report (Brazil)**: a new **Income tax** screen (on by default when the base currency
  is BRL, the language is Portuguese or the computer is on a Brazilian time zone, so it also shows
  up for people who track in dollars; can be turned on or off in Preferences) for the yearly
  declaration. Each wallet gets a **tax regime** (Brazilian exchange, foreign exchange,
  self-custody or **ignore**, which leaves the wallet out of the report); the report asks to
  classify the wallets that have none. It shows **Bens e Direitos** on December 31 of the year and of the
  year before (acquisition cost in BRL per type of asset and regime, average cost across wallets,
  group 08 code, required/optional, and a description ready to copy into the IRPF program), a
  **monthly summary** of sales and swaps (national sales with the R$ 35 thousand limit; foreign
  gains under Law 14,754 added up for the year) and a list of entries to check first (missing or
  estimated prices, more sold than held, missing exchange rates). Values are converted on the
  date of each operation with the Banco Central PTAX selling rate (IN RFB 2,291/2025, art. 11) (only dates and currency codes are sent;
  rates are cached). Self-custody follows the national rule by default (a setting can change it).
  **Aave accounts** count as self-custody: supplying and withdrawing collateral moves the cost
  without a sale (DeCripto “collateral deposit/return”), a liquidation is a sale, interest is
  listed as income at the value of the day, and loans appear as debts on December 31. The monthly summary also flags the
  months when the **DeCripto** is due (operations on foreign exchanges, Aave or self-custody above
  R$ 35 thousand, from July 2026) with the deadline. Export as
  CSV for spreadsheets in Portuguese. It is an estimate to check with an accountant. A note at the top invites people who found the report useful to
  support the project. The regime is
  kept in the export file (`taxRegime`).

## [1.20.0] — 2026-12-16

### Added
- **Swap between assets**: the transaction sheet has a new **Swap** tab. Pick the source wallet
  and asset and the amount sent, then the destination wallet (the same or another) and asset (one
  already in the wallet, any coin from the catalog or fiat cash). Both prices come from the market
  quote at the swap's date and the amount received is suggested from them; prices and amount can
  be changed before saving. The swap is recorded as a sell of the source at its price (realizing
  its result) and a buy of the destination for the same value, both marked “Swap” in the history.
  Deleting either leg deletes both; to change a swap, delete it and record it again. Kept in the
  export file (`swapId`, origin `swap`).
- **Ignore old transactions**: New deposits has a checkbox per transaction (all start checked)
  and a select-all box; “Ignore selected” drops the checked ones from the history. Ignored
  transactions stay stored, so a sync doesn't bring them back, but they no longer count toward
  own capital, the result, the reconciliation or wallet entries. They appear struck through on the
  account screen with a Restore button. Kept in the export file (`ignored`).

## [1.19.0] — 2026-12-14

### Added
- **Aave: start from now on an empty position**: when an Aave account is added (or moved to
  another address or network), the app first reads the position. If nothing is supplied or
  borrowed but the address has earlier transactions, it asks whether to classify them. Yes loads
  the old history as before; No sets a cutoff at that moment, and only supplies and borrows made
  from then on are read. The position screen shows “History from …” for accounts with a cutoff,
  and the cutoff is kept in the export file (`historyStart`).

## [1.18.0] — 2026-12-10

### Added
- **Import from CoinMarketCap**: the toolbar’s Import button is now a menu (Urutau · CoinMarketCap); the new option (also in the File menu) reads the portfolio’s
  “transaction history” CSV export into a wallet you pick. Buys and sells come in with their
  price, fee and note, with the export's time zone converted to UTC; other row types are listed
  and skipped. For each token you choose where it goes: the wallet's existing asset, a coin from
  the catalog (tickers shared by several coins are listed by market cap, and any coin can be
  searched by name), a new manual asset priced by the file, or nowhere. Rows already recorded are
  skipped, so importing the same file again is safe; prices that vary widely within a token are
  flagged before importing. The “portfolio overview” export is recognised and refused with a hint.
  A backup is made before every import.

## [1.17.1] — 2026-12-10

### Fixed
- Transactions table (and New deposits): the edit/delete column no longer breaks the row — its
  border and the sell-row tint line up with the rest again. The buttons now sit in a flex wrapper
  inside the cell instead of turning the cell itself into a flex box.

## [1.17.0] — 2026-12-10

### Added
- Asset transactions table: buys and sells are told apart at a glance. The type is a colored pill
  (▲ green for buys and incoming transfers, ▼ red for sells and outgoing transfers, grey for
  adjustments), each row has a matching colored edge, quantities are signed (+/−) and colored, and
  sell rows get a faint red tint.
- Asset transactions table: the Fee column gives way to **P&L** per transaction, in the base
  currency with the percentage below — buys show the open result of the lot against the current
  price (fees included in the cost), sells show the realized result against the average cost at the
  time of the sale. The cost engine now reports each transaction's cost basis and realized P&L.
- Bitcoin Mission: reached milestones turn gold, with a glowing gem on top of the tick and a shine
  sweeping across the label; the latest milestone reached pulses. Animations are off when the system
  asks for reduced motion.

## [1.16.1] — 2026-12-09

### Fixed
- Editing a transaction and switching the price currency to USDT no longer crashes the interface:
  values in non-ISO units (stablecoins) are now shown as "1.234,56 USDT" instead of making
  `Intl.NumberFormat` throw.

## [1.16.0] — 2026-12-09

### Added
- Website: frequently asked questions (with FAQPage structured data), four guides in English and
  Portuguese (real profit on Aave, health factor, private portfolio tracking, average cost), and a
  "Support Urutau" section with the donation addresses, QR codes and copy buttons. The sitemap and
  `llms.txt` list the new pages.
- Automatic updates: the new-version banner gains **Update now**, which downloads the release,
  checks its signature against the updater public key (now set), installs it and restarts the app,
  with download progress on the banner. It appears only when the release ships the signed updater
  packages (`latest.json`) and the install can replace itself (macOS, Windows, Linux AppImage);
  otherwise, or if installing fails, the banner keeps offering the download page. Nothing is
  installed without a click. Versions up to 1.15.1 don't have the updater, so they still need one
  manual download.

### Changed
- The download page, README and release notes explain that SmartScreen or an antivirus may warn
  about the unsigned Windows installer, and how to proceed.

## [1.15.1] — 2026-12-07

### Changed
- The download page moves to its own domain: **https://urutau.xyz** (Portuguese at
  https://urutau.xyz/pt/). The old GitHub Pages address redirects there. The "Download" button in
  the new version notice opens it, in the app's language.

### Changed
- The download page is now a landing page: a hero with the download button for the visitor's
  system, a reproduction of the app window, the three highlights (own capital on Aave V3, Bitcoin
  Mission and cash target), every feature, what leaves your computer and what doesn't, and the
  download section with first-launch notes and every version. Still in English and Portuguese,
  light and dark, with no third-party requests besides the GitHub API.
- The download page is easier to find for search engines and AI agents: a Portuguese version at
  `/pt/` already rendered in the HTML (the language switch moves between `/` and `/pt/`; old
  `?lang=pt` links still work), canonical and language links, structured data (schema.org
  `SoftwareApplication`), `robots.txt` that welcomes AI crawlers, `sitemap.xml`, `llms.txt` with a
  plain summary of the app for agents, and a 1200×630 link preview image.

## [1.15.0] — 2026-12-07

### Changed
- The app is now called **Urutau Ledger & DeFi**, or just **Urutau** (window, menus, tray, installers,
  download page and repository). "Mirador" was already in use, including in web3. The urutau is a
  Brazilian bird that spends the day perfectly still and camouflaged, always watching: it keeps an
  eye on your portfolio without drawing attention to it. Data, preferences and API keys stay where
  they were: the internal identifier did not change.
- New addresses: https://github.com/jdcarvalho/urutau-ledger-defi and
  https://jdcarvalho.github.io/urutau-ledger-defi/.
- New icon: the urutau's head, bark-colored, with its half-closed eyes; each iris is the
  portfolio's allocation ring from the previous icon.

## [1.14.0] — 2026-12-07

### Added
- New version check: the app looks at the project's GitHub releases a few seconds after it opens
  and every 6 hours, and when there is a newer version it shows a notice with **Download** (opens
  the download page in the browser), **What's new**, **Not now** and **Skip this version**. Only
  the app version is sent. Preferences › About has a switch to turn it off and a **Check now**
  button.
- The license and source code links in Preferences › About open in the default browser.

## [1.13.2] — 2026-12-07

### Added
- Download page in English and Portuguese, with an EN/PT switch at the top. English is the default;
  the link (`?lang=en` or `?lang=pt`) or the visitor's last choice take precedence.

### Changed
- README, contributing guide, changelog and the other repository texts are now in English, as are
  the installer descriptions (the backup file type is now "Mirador backup"). The app itself keeps
  both languages.

### Fixed
- The macOS release build failed without an Apple certificate: the workflow passed the signing
  variables as empty strings and Tauri tried to import a certificate that did not exist. They are
  now set only when the secret exists, and the app is signed ad hoc.
- Download page deployment, with the current versions of the GitHub Pages actions.

## [1.13.1] — 2026-12-07

### Fixed
- The Windows `.msi` installer was not built: the `&` in the backup file type description broke
  WiX. The description is now "Backup do Mirador".
- Release builds no longer show up as "-dirty" in Preferences › About.

## [1.13.0] — 2026-12-07

### Added
- **Support Mirador:** crypto donations straight to the project's wallets, with no middlemen. The
  window shows a QR code, the address and a copy button for Bitcoin and for EVM networks
  (Ethereum, Base, BNB Chain, Polygon and Arbitrum), with a network warning. It opens from the app
  menu, the sidebar and Preferences › About.

## [1.12.1] — 2026-12-07

### Added
- Download page (`site/`, on GitHub Pages) with the latest version for the visitor's system and
  the list of all versions, filterable by macOS, Windows and Linux.

### Changed
- The release uses the version's CHANGELOG section as its text, with a downloads table and
  first-launch instructions, and refuses to run outside a `vX.Y.Z` tag that matches `Cargo.toml`.
- Without the updater keys, the release ships without update packages instead of failing; without
  an Apple certificate, the macOS app is signed ad hoc.

### Fixed
- The auto-updater endpoint pointed to a placeholder repository (`OWNER`).

## [1.12.0] — 2026-12-07

### Changed
- License: the project moves from MIT to **AGPL-3.0-or-later** (`LICENSE` file, README and
  manifests). Preferences › About shows the license and a link to the source code.

## [1.11.0] — 2026-12-07

### Changed
- The app is now called **Mirador Ledger & DeFi**, or just **Mirador** for short (window, menu,
  Dock, tray and the installed app name). The long form appears on the welcome screen, in
  Preferences › About and in the backup file description. Data, API keys in the Keychain and
  automatic updates stay where they were: the internal identifier did not change.

## [1.10.0] — 2026-12-07

### Changed
- Portfolio and wallet summary in separate tiles: total balance highlighted, 24h change and P&L
  with the percentage in a colored pill (P&L gains its percentage over cost), and balance in other
  units as a list, one value per line with its code beside it.
- Asset price highlighted in the table (larger and bold).

### Fixed
- Badges such as "Aave V3" no longer wrap onto two lines in the table.

## [1.9.0] — 2026-12-07

### Changed
- Importing a JSON file first refreshes the coin catalog (when missing or older than 7 days, as on
  a fresh install), fills in the imported assets' logo and name from it and fetches quotes right
  after, so positions show up priced. Without internet, the import still works.

### Fixed
- With the screen locked, the window shortcuts work again: ⌘W (close), ⌘M (minimize), ⌘H (hide)
  and ⌘Q (quit). The app's own shortcuts stay disabled.

## [1.8.0] — 2026-12-07

### Added
- First-run setup: language, base currency, theme and whether the app asks for the fingerprint.
  Language and theme apply right away; the currency follows the language (USD in English, BRL in
  Portuguese) until chosen. Existing users do not see this screen.

### Changed
- Preferences save on every change (text fields half a second after the last keystroke); the Save
  button is gone and the top of the screen shows "Saving…" / "✓ Preferences saved".
- English is now the default language for a new install.
- "Aave" became "Aave V3" across the interface (sidebar, titles, messages and notes of generated
  transactions), since v4 is not supported yet.

## [1.7.0] — 2026-12-07

### Added
- Lock the app right away: 🔒 button in the toolbar, ⌘L shortcut (Ctrl+L on Windows and Linux) and
  "Lock now" in the tray menu. They appear when the lock is enabled in Preferences.

### Fixed
- With the lock enabled, the menu bar widget kept showing the balance while the app was in the
  background: the app now locks as soon as the grace period ends, even with the window out of
  sight, and hides balance, change and health factor from the tray at once. The fingerprint prompt
  only appears when the window comes back to the front, once per lock (cancelling does not make it
  loop), and the app's shortcuts are disabled while locked.

## [1.6.0] — 2026-12-07

### Added
- App lock with the system authentication (Preferences → Security): Touch ID on the Mac (with the
  Mac password as fallback), Windows Hello on Windows and the user password on Linux (the .deb
  package installs the polkit policy). It asks when the app opens and when the window comes back
  after being in the background, minimized or hidden for longer than the configured time (default
  1 minute; 0 = always). Turning it on or off also asks for authentication. While locked, the tray
  shows no values. It locks the screen, not the data file.

## [1.5.0] — 2026-12-07

### Added
- Preferences show the database (SQLite) path and let you move it to another folder, or back to
  the default location. The app writes a consistent copy at the destination, switches to it
  without restarting and deletes the old one; if the chosen folder is unavailable at startup
  (e.g. a disconnected drive), the app opens the database from the default location and says so in
  Preferences.

### Changed
- One network per Aave account: each network has its own history, own capital and result. Picking
  more than one network when creating or editing an account creates one account per network, at
  the same address. Older multi-network accounts are split automatically when the app opens (or
  on import), carrying events, classifications and the latest snapshot of each network.

### Fixed
- Editing an Aave account did not read the data again: the account now syncs on save, and changing
  the address or network deletes the old history (after confirmation) before reading the new one.

## [1.4.0] — 2026-12-07

### Added
- "⋯" button next to each Aave account in the sidebar (as for wallets) to edit the account;
  double-clicking the name also opens the editor.

## [1.3.0] — 2026-12-07

### Added
- Aave deposit with a source wallet: when marking a supply as own capital, choose which wallet the
  funds came from (e.g. HODL). The app records the outflow from that wallet at average cost, with
  no gain or loss and the origin "Sent to Aave V3", and the portfolio total does not count the same
  BTC twice. Unmarking own capital or changing the wallet redoes the outflow; "Came from outside
  the app" takes nothing from any wallet.
- BTC amounts in BTC or sats in the transaction form, with the unit remembered.

## [1.2.2] — 2026-12-05

### Changed
- Less use of the free CoinGecko quota:
  - pegged stablecoins (USDC, USDT, DAI, BRZ, EURC…) are left out of quote refreshes and instant
    lookups: they are worth 1 unit of their reference currency without hitting the network;
  - exchange rates are only requested again when the saved one is older than 1 hour;
  - quotes for a new coin and asset charts try Binance first (public, no monthly quota) and
    CoinGecko only after that;
  - historical prices for Aave events: one daily series per coin (up to 1000 days from Binance or
    365 from CoinGecko) instead of one call per day; the per-day call stays as a last resort.

## [1.2.1] — 2026-12-05

### Changed
- Positions table without the 7-day chart column (the 7d change is still shown as a number).
- Thin, nearly transparent scrollbars across the app, more visible on hover, from the first render
  (before, macOS showed the native scrollbar until the first scroll).
- The positions table grows with the page, without its own vertical scroll, and the allocation
  moves below the table when the app area is narrow, so the table fits without horizontal scroll.

### Fixed
- At some window widths, the main area scrolled sideways and cut off content on the left.

## [1.2.0] — 2026-12-05

### Added
- Bitcoin Mission per wallet: enable it when editing the wallet, set the target (suggested: 1 BTC)
  and the size of each milestone (default: 0.1 BTC). The wallet shows a bar with the milestones
  filled up to the current balance, how many milestones were reached and how much is left to the
  next one and to the target. BTC and wrapped BTC (WBTC, cbBTC, tBTC) count 1:1. The mission is
  included in the JSON export.

### Fixed
- A new coin had no quote until the next batch refresh. Now, when picking the coin in the
  transaction form, the app fetches its quote right away (skipping the batch's 60 s reuse window
  and falling back to Binance if CoinGecko refuses). Saving without a price also fetches the quote
  before estimating.

## [1.1.1] — 2026-12-05

### Fixed
- Blank window in the desktop app: ECharts did not initialize with `freezePrototype` enabled.
- Stablecoins without a quote: USDC, USDT, DAI and others are now worth exactly 1 USD (BRZ = 1 BRL,
  EURC = 1 EUR), regardless of depegs, in the table, the cash target and the Aave calculations.
- Deletions happened without waiting for confirmation in the desktop app (Tauri's
  `window.confirm` is asynchronous). Every confirmation now uses the native dialog and waits for
  the answer.
- The asset chart became "unavailable" when switching periods once the free CoinGecko tier hit its
  rate limit. Charts are now cached (5 min to 2 h, depending on the period), fall back to Binance
  candles and, as a last resort, show the last series obtained. The previous chart stays on screen
  while the new period loads, and there is a "Try again" button.

### Changed
- These also ask for confirmation now: importing with "Replace everything", recording a rebalance
  and creating an Aave adjustment.
- macOS: the close button hides the window; the app stays in the menu bar and the Dock and only
  quits with ⌘Q.

### Added
- Version, commit and build date visible in the app (sidebar, Preferences → About and the macOS
  "About" panel).
- Error screen when the interface fails to start, logged to the app log.

## [1.1.0] — 2026-12-05

### Added
- First complete version: wallets, transactions and average cost, batched quotes with cache and
  fallback, table, summary, allocation and multiple units, cash target and rebalancing, JSON
  export/import with backups, preferences, read-only Aave positions with own capital, withdrawals
  to HOLD, tray and shortcuts.
