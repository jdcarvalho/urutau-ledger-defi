<p align="center">
  <img src="src-tauri/icons/128x128@2x.png" width="96" height="96" alt="Urutau icon" />
</p>

<h1 align="center">Urutau Ledger &amp; DeFi</h1>

<p align="center">
  <strong>Your crypto portfolio and your Aave V3 positions, on your own computer.</strong><br />
  No account, no server, no telemetry. Free software for macOS, Windows and Linux.
</p>

<p align="center">
  <a href="https://urutau.xyz/"><strong>⬇ Download Urutau</strong></a>
  &nbsp;·&nbsp;
  <a href="https://github.com/jdcarvalho/urutau-ledger-defi/releases">All versions</a>
  &nbsp;·&nbsp;
  <a href="CONTRIBUTING.md">Contribute</a>
</p>

![Urutau overview: total balance, 24h change, P&L, balance in other units, positions table and allocation](assets/screenshots/visao-geral.png)

<sub>Screenshots show the app in Portuguese with sample data. The app is available in English and Portuguese.</sub>

> **Why "Urutau"?** The urutau (*Nyctibius griseus*), also known as the common potoo, is a
> Brazilian bird that spends the day perfectly still and camouflaged on a branch, always watching.
> That is the idea: an app that keeps an eye on your portfolio and your Aave positions without
> exposing them to anyone.

## Why Urutau

- **Your data stays with you.** Everything lives in a local database. No sign-up, no login and no
  server of ours in the middle. Export everything to an open JSON file whenever you want.
- **Real average cost.** Every purchase recalculates the average price, and P&L is shown in your
  base currency, US dollars, BTC or ETH.
- **DeFi without the confusion.** On Aave V3, Urutau separates what is yours from what is
  borrowed and shows whether the position is really paying off.
- **Discipline built in.** A cash target with rebalancing suggestions and a mission to stack
  Bitcoin, milestone by milestone.

## Highlights

### Aave V3: own capital, leverage and expenses kept apart

Enter just the public address (or the ENS name). Urutau reads supply, borrow, health factor, LTV
and the full history across 11 networks, without ever asking for a private key or a wallet
connection.

Every event in the timeline is classified:

- **Own capital:** what came out of your pocket, including the wallet the deposit came from.
- **Leverage:** what was borrowed and went back into the position.
- **Expense:** what left Aave for your life, with the reason.

With that, the app shows the result on own capital in BTC, ETH and USD, how much capital has
already been recovered, how much is still at risk, and realized and unrealized profit. You can
also simulate a withdrawal and see the projected health factor before doing it.

![Aave V3 account screen with health factor, result per unit, supply, borrow and a classified timeline](assets/screenshots/aave-v3.png)

### Bitcoin Mission

Set a BTC target for a wallet (for example, 1 BTC in the cold wallet) and follow the progress over
ten milestones, with how much is left to the next one and to the target.

![Bitcoin Mission bar at 0.15 of 1 BTC with its ten milestones](assets/screenshots/missao-bitcoin.png)

### Cash percentage always in range

Choose a cash percentage per wallet (for example, 20% ± 3 points). When cash drifts out of range,
Urutau suggests how much of each asset to buy or sell, in proportion to its weight, and shows the
new average cost. Record, snooze or dismiss it with one click.

![Cash at 28.6%, out of the 20% ± 3 range, and the buy suggestion split between BTC and ETH](assets/screenshots/caixa-rebalanceamento.png)

## Everything it does

**Wallets and transactions**
- Exchange wallets, cold wallets or anything you like, with an icon and a color; archive them,
  hide them from the total or reorder them.
- Buys, sells and transfers between wallets, with the average cost recalculated on every edit.
- Price or total paid are optional: without them, the cost is marked as "estimated".
- Bitcoin in BTC or in sats, whichever you prefer.
- Manual assets for anything without a public quote.

**Quotes and views**
- Quotes from CoinGecko or CoinMarketCap, with Binance as a fallback and caching to stay within
  free quotas.
- A catalog of thousands of coins with logos, searchable offline.
- Summary with total balance, 24h change, P&L and balance in other units (USD, BTC, ETH).
- Positions table with 1h, 24h and 7d change and an allocation chart.
- Asset detail with a candlestick or line chart (15 minutes to 1 month per candle), with open, high,
  low, close and volume, plus indicators (moving averages, Bollinger, MACD, RSI and others)
  and drawings saved per coin (trend lines, channels, Fibonacci retracement and projection).

**Aave V3**
- Read-only positions by address or ENS, across 11 networks, with incremental history.
- Health factor alert, with a system notification while the app is open, and a notice for new
  deposits.
- Withdrawals split into recovered capital and realized profit, sent to your HODL wallet.
- Reconciliation of interest and history gaps, with a one-click adjustment.

**Privacy and security**
- Lock with the system authentication (Touch ID on the Mac, Windows Hello on Windows, the user
  password on Linux) and instant lock with ⌘L (Ctrl+L).
- Privacy mode to hide amounts on screen.
- Optional encryption of the database and the automatic backups (SQLCipher). No password needed: the
  key stays in the system's vault. You can set a password, and a recovery key opens the database on
  any computer.
- API keys stored in the operating system's vault (Keychain, Credential Manager or Secret Service).

**Day to day**
- Balance, change and lowest health factor in the menu bar or the system tray.
- Backup and restore as documented JSON, with ten automatic backups and import by double-clicking
  or dragging the file.
- Import the transaction history of a CoinMarketCap portfolio (CSV) into a wallet, choosing for
  each token an existing asset, a coin from the catalog or a manual asset; repeated rows are skipped.
- Choose where the database lives (for example, in a synced folder).
- Light and dark themes, English and Portuguese, and keyboard shortcuts.

## Privacy

Urutau has no telemetry. Quote APIs only receive coin IDs. The Aave API and RPC nodes only
receive the public address being looked up. Your balances, transactions and notes never leave your
computer.

## Installation

Download the installer for your system from the
[download page](https://urutau.xyz/):

| System | File |
| --- | --- |
| macOS 12 or later (Intel and Apple Silicon) | `.dmg` |
| Windows 10 and 11 | `.exe` (or `.msi`) |
| Linux | `.AppImage` or `.deb` |

The installers are not signed by Apple or Microsoft yet. On first launch:

- **macOS:** if the system blocks the app, open System Settings › Privacy & Security and click
  **Open Anyway**.
- **Windows:** if SmartScreen or your antivirus warns you, click **More info › Run anyway** (or
  allow the file in the antivirus). This happens with new apps that are not signed yet.

## Support the project

Urutau is free, ad-free and has no paid plan. If it helps you, consider a crypto donation,
straight to the project's wallets (also on the [website](https://urutau.xyz/#support), with QR
codes, and in the app, under **Support Urutau**):

| Coin | Networks | Address |
| --- | --- | --- |
| Bitcoin | Bitcoin (on-chain) | `bc1qmkdulcy5fx7xe5e8zahd8tm69hpmnncscw0wgr` |
| ETH, BNB, POL, USDC, USDT | Ethereum, Base, BNB Chain, Polygon, Arbitrum | `0x0007a8eCEEae0702ECf83B232B40a83E2e8a65dD` |

Use only the networks listed and double-check the address before sending. Donations are voluntary
and non-refundable.

## Contribute

Urutau is built with Rust and React, and all help is welcome: bug reports, translations, ideas,
testing on other systems and code. Start with the [contributing guide](CONTRIBUTING.md).

## License

Urutau Ledger & DeFi is free software under the [GNU Affero General Public License](LICENSE),
version 3 or (at your option) any later version (`AGPL-3.0-or-later`).

In short: anyone who distributes the app, modified or not, or offers a modified version over a
network (as a website or service), must make the complete source code available under the same
license. The program comes with no warranty; see the full text in [LICENSE](LICENSE).

The license covers the code, not the name: "Urutau Ledger & DeFi", "Urutau" and the icon identify
the official releases. Modified versions must use a different name.
