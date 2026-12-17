import { beforeEach, describe, expect, it } from "vitest";
import { mockInvoke, resetMock } from "./backend";
import type { BuySimulation } from "../bindings/BuySimulation";
import type { DefiPositionView } from "../bindings/DefiPositionView";
import type { PortfolioView } from "../bindings/PortfolioView";
import type { RebalanceView } from "../bindings/RebalanceView";
import type { Transaction } from "../bindings/Transaction";
import type { Wallet } from "../bindings/Wallet";

const call = <T>(cmd: string, args: Record<string, unknown> = {}) => mockInvoke(cmd, args) as Promise<T>;

describe("mock backend", () => {
  beforeEach(() => resetMock());

  it("implements every command of the api contract", async () => {
    const { readFileSync } = await import("node:fs");
    const { join } = await import("node:path");
    const src = readFileSync(join(__dirname, "..", "api.ts"), "utf8");
    const { mockCommands } = await import("./backend");
    const used = [...src.matchAll(/invoke<[^>]*>\("([a-z_]+)"/g)].map((m) => m[1]);
    expect(used.length).toBeGreaterThan(30);
    for (const c of used) expect(mockCommands).toContain(c);
  });

  it("simulates the PRD use case 4 average cost (R$ 300.000 → R$ 312.500)", async () => {
    const sim = await call<BuySimulation>("simulate_buy", {
      input: {
        assetId: "a-ld-btc",
        coinId: null,
        quantity: "0.05",
        unitPrice: "350000",
        fee: "0",
        currency: "BRL",
      },
    });
    expect(sim.currentAvgCost).toBe("300000");
    expect(sim.newAvgCost).toBe("312500");
  });

  it("saves a buy without price as a market estimate", async () => {
    const tx = await call<Transaction>("save_transaction", {
      input: {
        id: null,
        assetId: "a-ld-btc",
        type: "buy",
        quantity: "0.01",
        unitPrice: null,
        totalPaid: null,
        priceCurrency: "BRL",
        fee: "0",
        feeCurrency: null,
        fundingSource: "own",
        borrowRoundId: null,
        date: new Date().toISOString(),
        note: null,
      },
    });
    expect(tx.priceSource).toBe("market_estimate");
    expect(tx.unitPrice).toBe("440000");
  });

  it("rejects invalid input with translatable codes", async () => {
    await expect(
      call("create_wallet", { input: { name: " ", color: "#000", icon: null, description: null } }),
    ).rejects.toMatchObject({
      code: "wallet.name_required",
    });
  });

  it("aggregates the consolidated view and includes Aave rows", async () => {
    const v = await call<PortfolioView>("get_portfolio_view", { walletId: null });
    const btc = v.rows.find((r) => r.key === "coin:bitcoin")!;
    expect(btc.walletIds).toHaveLength(2);
    expect(v.rows.some((r) => r.source === "aave" && r.isDebt)).toBe(true);
    expect(v.allocation.length).toBeGreaterThan(0);
  });

  it("suggests rebalancing and registering brings cash back to target", async () => {
    const r = await call<RebalanceView>("get_rebalance", { walletId: "w-binance" });
    expect(r.suggestion?.action).toBe("buy");
    await call("apply_rebalance", { walletId: "w-binance" });
    const after = await call<RebalanceView>("get_rebalance", { walletId: "w-binance" });
    expect(after.status?.inBand).toBe(true);
    expect(Math.abs(Number(after.status!.cashPct) - 20)).toBeLessThan(0.01);
  });

  it("reports the PRD Aave example (0,3 BTC → +0,02125 BTC)", async () => {
    const v = await call<DefiPositionView>("get_defi_position", { accountId: "d-aave" });
    const btc = v.report.units.find((u) => u.unit === "BTC")!;
    expect(btc.netWorth).toBe("0.32125");
    expect(btc.totalResult).toBe("0.02125");
    expect(v.report.resultUsd).toBe("7700");
  });

  it("requires a reason to mark a borrow as expense", async () => {
    await expect(
      call("classify_event", {
        input: {
          eventId: "e-2",
          classification: "expense",
          reason: null,
          note: null,
          destinationWalletId: null,
          sourceWalletId: null,
          ignored: false,
        },
      }),
    ).rejects.toMatchObject({ code: "defi.reason_required" });
  });

  it("records a swap as linked sell and buy legs and deletes both together", async () => {
    const before = (await call<Transaction[]>("list_transactions", { assetIds: ["a-bn-eth"] })).length;
    const legs = await call<Transaction[]>("swap", {
      input: {
        fromAssetId: "a-bn-btc",
        toAssetId: "a-bn-eth",
        fromQuantity: "0.1",
        toQuantity: "2",
        unitPrice: "300000",
        priceCurrency: "brl",
        date: new Date().toISOString(),
        note: null,
      },
    });
    expect(legs.map((l) => l.type)).toEqual(["sell", "buy"]);
    expect(legs[0].swapId).toBeTruthy();
    expect(legs[0].swapId).toBe(legs[1].swapId);
    expect(legs[1].unitPrice).toBe("15000");
    expect(legs.every((l) => l.origin === "swap" && l.priceCurrency === "BRL")).toBe(true);
    await expect(
      call("save_transaction", { input: { ...legs[1], totalPaid: null, id: legs[1].id } }),
    ).rejects.toMatchObject({
      code: "tx.swap_not_editable",
    });
    await call("delete_transaction", { id: legs[0].id });
    expect((await call<Transaction[]>("list_transactions", { assetIds: ["a-bn-eth"] })).length).toBe(before);
  });

  it("refuses a swap above the balance or into the same asset", async () => {
    const input = {
      fromAssetId: "a-bn-btc",
      toAssetId: "a-bn-eth",
      fromQuantity: "999",
      toQuantity: "1",
      unitPrice: "1",
      priceCurrency: "BRL",
      date: new Date().toISOString(),
      note: null,
    };
    await expect(call("swap", { input })).rejects.toMatchObject({ code: "tx.insufficient_quantity" });
    await expect(
      call("swap", { input: { ...input, fromQuantity: "0.01", toAssetId: "a-bn-btc" } }),
    ).rejects.toMatchObject({
      code: "tx.swap_same_asset",
    });
  });

  it("quotes a price for an existing asset and for a catalog coin not in the portfolio", async () => {
    const date = new Date().toISOString();
    const held = await call<string | null>("price_quote", {
      query: { assetId: "a-bn-btc", kind: null, coinId: null, symbol: null, currency: "BRL", date },
    });
    expect(Number(held)).toBeGreaterThan(0);
    const fiat = await call<string | null>("price_quote", {
      query: { assetId: null, kind: "fiat", coinId: null, symbol: "BRL", currency: "BRL", date },
    });
    expect(fiat).toBe("1");
  });

  it("creates wallets", async () => {
    const w = await call<Wallet>("create_wallet", {
      input: { name: "HOLD", color: "#000", icon: null, description: null },
    });
    expect(w.rebalanceBandPct).toBe("3");
  });
});

describe("Aave accounts: one network each", () => {
  beforeEach(() => resetMock());
  const input = (chains: string[], id: string | null = null) => ({
    input: {
      id,
      address: "0x5e7a0c1d9b3f24e86a1c0d4b7f92e3a8c6b1d0f4",
      label: "Aave",
      chains,
      displayUnits: ["BTC"],
    },
  });

  it("refuses several networks or a network the address already has", async () => {
    await expect(call("save_defi_account", input(["base", "polygon"]))).rejects.toMatchObject({
      code: "defi.one_chain",
    });
    await expect(call("save_defi_account", input(["ethereum"]))).rejects.toMatchObject({
      code: "defi.duplicate_account",
    });
    await expect(call("save_defi_account", input(["arbitrum"]))).resolves.toMatchObject({
      chains: ["arbitrum"],
    });
  });

  it("sets the history cutoff only on a new account that skips the past", async () => {
    const base = input(["arbitrum"]).input;
    const skipped = (await call("save_defi_account", { input: { ...base, skipPastHistory: true } })) as {
      id: string;
      historyStart: string | null;
    };
    expect(skipped.historyStart).not.toBeNull();
    const edited = (await call("save_defi_account", {
      input: { ...base, id: skipped.id, label: "Outro", skipPastHistory: false },
    })) as { historyStart: string | null };
    expect(edited.historyStart).toBe(skipped.historyStart);
    const full = (await call("save_defi_account", {
      input: { ...input(["base"]).input, skipPastHistory: false },
    })) as { historyStart: string | null };
    expect(full.historyStart).toBeNull();
  });
});

describe("ignoring old transactions", () => {
  beforeEach(() => resetMock());

  it("drops them from new deposits and restores them", async () => {
    const pending = (await call("list_new_deposits", {})) as { id: string }[];
    expect(pending.length).toBeGreaterThan(0);
    const ids = pending.map((e) => e.id);
    await expect(call("set_events_ignored", { eventIds: ids, ignored: true })).resolves.toBe(ids.length);
    await expect(call("list_new_deposits", {})).resolves.toHaveLength(0);
    await expect(call("set_events_ignored", { eventIds: ids, ignored: false })).resolves.toBe(ids.length);
    await expect(call("list_new_deposits", {})).resolves.toHaveLength(ids.length);
  });
});
