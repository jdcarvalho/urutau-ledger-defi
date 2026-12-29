import { act, type RefObject } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";

// Canvas is not available in jsdom: replace the chart with a stub.
vi.mock("./components/EChart", () => ({
  EChart: ({ ariaLabel }: { ariaLabel: string }) => <div role="img" aria-label={ariaLabel} />,
  cssVar: () => "",
}));

vi.mock("./components/CandleChart", () => ({
  CandleChart: (p: {
    ref: RefObject<ChartHandle | null>;
    ariaLabel: string;
    log: boolean;
    indicators: ActiveIndicator[];
    drawings: ChartDrawing[];
    tool: DrawingTool | null;
    onDrawn: (d: ChartDrawing) => void;
    onSelect: (id: string, selected: boolean) => void;
    onRemoveIndicator: (id: string) => void;
    onEdit: (item: ChartItem) => void;
  }) => (
    <div
      ref={() => {
        // One day per px.
        const day = 86_400_000;
        p.ref.current = {
          area: () => ({ width: 1e6, height: 1e6, bar: 8 }),
          toSpots: (ps) => ps.map((q) => ({ x: Date.parse(q.t) / day, y: q.price })),
          toPoints: (ss) => ss.map((s) => ({ t: new Date(s.x * day).toISOString(), price: s.y })),
        };
      }}
      role="img"
      aria-label={p.ariaLabel}
      data-log={String(p.log)}
      data-prices={p.drawings.map((d) => d.points[0].price).join(" ")}
      data-indicators={p.indicators
        .map((x) =>
          [x.id, x.params.join("/"), ...(x.levels ? [`${x.levels.upper}-${x.levels.lower}`] : [])].join(":"),
        )
        .join(" ")}
      data-drawings={p.drawings.map((d) => `${d.tool}@${d.coinId}`).join(" ")}
      data-tool={p.tool ?? ""}
      onClick={() => {
        const { tool } = p;
        const points = [{ t: "2026-12-01T00:00:00.000Z", price: 80000 }];
        if (tool)
          p.onDrawn({
            id: `d-${tool}`,
            coinId: "",
            tool,
            points,
            color: "#3d8bfd",
            text: null,
            style: DEFAULT_STYLE,
          });
        else p.onSelect(p.drawings[0].id, true);
      }}
      onDoubleClick={() => p.onRemoveIndicator(p.indicators[0].id)}
      onContextMenu={() =>
        p.onEdit(p.drawings.length > 0 ? { drawing: p.drawings[0].id } : { indicator: p.indicators[0].id })
      }
    />
  ),
}));

import App from "./App";
import { appLoaded } from "./test-app";
import { emitLocal } from "./events";
import { api } from "./api";
import type { ChartDrawing } from "./bindings/ChartDrawing";
import type { DrawingTool } from "./bindings/DrawingTool";
import type { ChartHandle, ChartItem } from "./components/CandleChart";
import { DEFAULT_STYLE } from "./lib/drawings";
import { INDICATOR_IDS, type ActiveIndicator } from "./lib/indicators";
import "./i18n";
import { resetMock } from "./mock/backend";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
const flush = () => act(() => new Promise((r) => setTimeout(r, 30)));

let host: HTMLDivElement;
beforeAll(() => {
  window.matchMedia ??= (() => ({
    matches: false,
    addEventListener() {},
    removeEventListener() {},
  })) as never;
});
afterEach(() => {
  host?.remove();
  resetMock();
});

async function mount() {
  host = document.createElement("div");
  document.body.appendChild(host);
  const root = createRoot(host);
  await act(async () => root.render(<App />));
  await appLoaded(host);
  await flush();
  await flush();
  return root;
}

const click = async (el: Element | null | undefined) => {
  expect(el).toBeTruthy();
  await act(async () => (el as HTMLElement).click());
  await flush();
};
const byText = (text: string) =>
  Array.from(document.querySelectorAll("button, a")).find((b) => b.textContent?.includes(text));

const type = async (el: Element | null, value: string) => {
  expect(el).toBeTruthy();
  const input = el as HTMLInputElement;
  const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
  await act(async () => {
    setter.call(input, value);
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await flush();
};

describe("App (mock backend)", () => {
  it("renders the consolidated portfolio with summary, table and sidebar", async () => {
    await mount();
    expect(document.body.textContent).toContain("Saldo total");
    expect(document.querySelectorAll("table.positions tbody tr").length).toBeGreaterThan(3);
    expect(document.body.textContent).toContain("Binance");
    expect(document.body.textContent).toContain("Aave principal");
  });

  it("collapses the sidebar to icons, resizes it and remembers both", async () => {
    localStorage.removeItem("urutau.sidebar");
    const root = await mount();
    const frame = () => document.querySelector<HTMLElement>(".sidebar-frame")!;
    expect(frame().style.width).toBe("220px");

    const edge = document.querySelector(".sidebar-edge")!;
    const pointer = (type: string, clientX: number) =>
      act(async () => void edge.dispatchEvent(new MouseEvent(type, { bubbles: true, button: 0, clientX })));
    await pointer("pointerdown", 220);
    await pointer("pointermove", 300);
    await pointer("pointerup", 300);
    expect(frame().style.width).toBe("300px");

    await click(document.querySelector(".sidebar-toggle"));
    expect(frame().classList.contains("collapsed")).toBe(true);
    expect(frame().textContent).not.toContain("Binance");
    // The icons still say what they are and still navigate.
    await click(document.querySelector('.sidebar [aria-label="Binance"]'));
    expect(document.querySelector(".cashbar")).toBeTruthy();

    await act(async () => root.unmount());
    host.remove();
    await mount();
    expect(frame().classList.contains("collapsed")).toBe(true);
    await click(document.querySelector(".sidebar-toggle"));
    expect(frame().style.width).toBe("300px");
    localStorage.removeItem("urutau.sidebar");
  });

  it("opens a wallet with cash bar and rebalance suggestion", async () => {
    await mount();
    await click(byText("Binance"));
    expect(document.querySelector(".cashbar")).toBeTruthy();
    expect(document.body.textContent).toContain("Sugestão de rebalanceamento");
  });

  it("navigates to the Aave position, deposits, preferences and asset detail", async () => {
    await mount();
    await click(byText("Aave principal"));
    expect(document.body.textContent).toContain("0,02125 BTC");
    await click(byText("Novos depósitos"));
    expect(document.body.textContent).toContain("Capital próprio");
    await click(byText("Preferências"));
    expect(document.body.textContent).toContain("Moeda base");
    await click(byText("Dashboard"));
    await flush();
    // The dashboard lists the Aave market with its health factor and liquidation price.
    const aave = document.querySelector('[aria-label="Contas Aave"]');
    expect(aave?.textContent).toContain("Aave principal");
    expect(aave?.textContent).toContain("Preço de liquidação");
    expect(aave?.querySelector(".aave-hf")?.textContent).toMatch(/\d,\d\d/);
    await click(document.querySelector("table.positions tbody tr.clickable"));
    expect(document.body.textContent).toContain("Transações");
  });

  it("lists only the latest year of transactions until another is picked", async () => {
    const lastYear = new Date().getFullYear();
    const save = (date: string) =>
      api.saveTransaction({
        id: null,
        assetId: "a-bn-btc",
        type: "buy",
        quantity: "0.01",
        unitPrice: "50000",
        totalPaid: null,
        priceSource: null,
        priceCurrency: "BRL",
        fee: "0",
        feeCurrency: null,
        fundingSource: "own",
        borrowRoundId: null,
        date,
        note: null,
      });
    await save("2020-05-10T12:00:00.000Z");
    await save(new Date().toISOString());
    await mount();
    await click(byText("Binance"));
    const row = Array.from(document.querySelectorAll("table.positions tbody tr.clickable")).find((r) =>
      r.textContent?.includes("Bitcoin"),
    );
    await click(row);
    const years = () => [
      ...new Set(
        Array.from(document.querySelectorAll(".tx-month")).map((m) => /\d{4}/.exec(m.textContent!)![0]),
      ),
    ];
    const pick = (text: string) =>
      click(Array.from(document.querySelectorAll(".txs-head button")).find((b) => b.textContent === text));
    expect(years()).toEqual([String(lastYear)]);
    await pick("2020");
    expect(years()).toEqual(["2020"]);
    await pick("Todos");
    expect(years()).toContain("2020");
    expect(years()).toContain(String(lastYear));
  });

  it("pages the Aave timeline by 50 events", async () => {
    const original = api.getDefiPosition;
    const spy = vi.spyOn(api, "getDefiPosition").mockImplementation(async (id) => {
      const view = await original(id);
      const events = Array.from({ length: 120 }, (_, i) => ({
        ...view.events[0],
        id: `ev-${i}`,
        amount: `${i + 1}`,
      }));
      return { ...view, events };
    });
    try {
      await mount();
      await click(byText("Aave principal"));
      const items = () => document.querySelectorAll(".timeline > li").length;
      const pagers = () => Array.from(document.querySelectorAll(".pager"));
      const button = (pager: Element, text: string) =>
        Array.from(pager.querySelectorAll("button")).find((b) => b.textContent!.includes(text))!;
      expect(items()).toBe(50);
      expect(pagers()).toHaveLength(2);
      expect(pagers()[0].textContent).toContain("1–50 de 120");
      expect(button(pagers()[0], "Anterior").disabled).toBe(true);
      await click(button(pagers()[1], "Próxima"));
      expect(pagers()[0].textContent).toContain("Página 2 de 3");
      await click(button(pagers()[0], "Próxima"));
      expect(items()).toBe(20);
      expect(pagers()[0].textContent).toContain("101–120 de 120");
      expect(button(pagers()[0], "Próxima").disabled).toBe(true);
    } finally {
      spy.mockRestore();
    }
  });

  it("charts an asset in USD candles, by interval, with the base currency as an option", async () => {
    localStorage.clear();
    await mount();
    await click(document.querySelector("table.positions tbody tr.clickable"));
    const label = () => document.querySelector('.chart-wrap [role="img"]')?.getAttribute("aria-label");
    const option = (text: string) =>
      Array.from(document.querySelectorAll(".chart-bar button")).find((b) => b.textContent === text);
    expect(label()).toMatch(/ 1D USD$/);
    expect(option("Velas")?.getAttribute("aria-checked")).toBe("true");
    await click(option("4h"));
    expect(label()).toMatch(/ 4h USD$/);
    await click(option("BRL"));
    expect(label()).toMatch(/ 4h BRL$/);
    localStorage.clear();
  });

  it("turns chart indicators on, ignores invalid periods and remembers the choice", async () => {
    localStorage.clear();
    const root = await mount();
    const open = () => click(document.querySelector("table.positions tbody tr.clickable"));
    const drawn = () =>
      document.querySelector(".chart-wrap [data-indicators]")?.getAttribute("data-indicators");
    await open();
    expect(drawn()).toBe("");
    await click(byText("Médias"));
    expect(drawn()).toBe("MA:20/50/200");
    await click(byText("Indicadores"));
    const list = () => Array.from(document.querySelectorAll(".indicator-list button"));
    expect(list()).toHaveLength(INDICATOR_IDS.length);
    await type(document.querySelector('[role="dialog"] input[type="search"]'), "força");
    expect(list()).toHaveLength(1);
    await click(list()[0]);
    const row = (text: string) =>
      Array.from(document.querySelectorAll(".indicator-row")).find((r) => r.textContent?.includes(text))!;
    const period = () => row("RSI").querySelector('input[type="number"]');
    await type(period(), "21");
    expect(drawn()).toBe("MA:20/50/200 RSI:21:70-30");
    await type(period(), "0");
    expect(period()?.getAttribute("aria-invalid")).toBe("true");
    expect(drawn()).toBe("MA:20/50/200 RSI:21:70-30");
    await act(async () => root.unmount());
    await mount();
    await open();
    expect(drawn()).toBe("MA:20/50/200 RSI:21:70-30");
    // Removed from the legend on the chart and from the window.
    await act(async () => {
      document
        .querySelector(".chart-wrap [data-indicators]")
        ?.dispatchEvent(new MouseEvent("dblclick", { bubbles: true }));
    });
    expect(drawn()).toBe("RSI:21:70-30");
    await click(byText("Indicadores"));
    await click(document.querySelector('[aria-label="Remover IFR (RSI)"]'));
    expect(drawn()).toBe("");
    localStorage.clear();
  });

  it("draws on the chart, keeps the drawing for the coin and deletes it", async () => {
    localStorage.clear();
    const root = await mount();
    const open = () => click(document.querySelector("table.positions tbody tr.clickable"));
    const chart = () => document.querySelector(".chart-wrap [data-drawings]")!;
    await open();
    await click(document.querySelector('[aria-label="Retração de Fibonacci"]'));
    expect(chart().getAttribute("data-tool")).toBe("fib_retracement");
    expect(document.body.textContent).toContain("Clique onde o movimento começou e onde terminou.");
    await click(chart());
    expect(chart().getAttribute("data-tool")).toBe("");
    expect(chart().getAttribute("data-drawings")).toBe("fib_retracement@bitcoin");
    await act(async () => root.unmount());
    await mount();
    await open();
    expect(chart().getAttribute("data-drawings")).toBe("fib_retracement@bitcoin");
    await click(chart());
    await act(async () => void window.dispatchEvent(new KeyboardEvent("keydown", { key: "Delete" })));
    expect(chart().getAttribute("data-drawings")).toBe("");
    const press = (key: string, shiftKey = false) =>
      act(
        async () => void window.dispatchEvent(new KeyboardEvent("keydown", { key, metaKey: true, shiftKey })),
      );
    await press("z");
    expect(chart().getAttribute("data-drawings")).toBe("fib_retracement@bitcoin");
    await press("Z", true);
    expect(chart().getAttribute("data-drawings")).toBe("");

    // Another device draws and turns an indicator on: Urutau Sync brings both to the open chart.
    const points = [{ t: "2026-12-01T00:00:00Z", price: 1 }];
    await api.saveDrawing({
      id: "far",
      coinId: "bitcoin",
      tool: "ray",
      points,
      color: "#3d8bfd",
      text: null,
      style: DEFAULT_STYLE,
    });
    await api.saveChartIndicators({ SAR: { on: true, params: [] } });
    await act(async () => {
      emitLocal("urutau-synced", { status: null, run: { applied: 2 } });
      await new Promise((r) => setTimeout(r, 50));
    });
    expect(chart().getAttribute("data-drawings")).toBe("ray@bitcoin");
    expect(chart().getAttribute("data-indicators")).toContain("SAR");
    localStorage.clear();
  });

  it("copies a drawing, also to another coin, and switches the price scale", async () => {
    localStorage.clear();
    const root = await mount();
    const rows = () => document.querySelectorAll("table.positions tbody tr.clickable");
    const chart = () => document.querySelector(".chart-wrap [data-drawings]")!;
    const at = (name: string) => chart().getAttribute(`data-${name}`);
    const press = (key: string) =>
      act(async () => void window.dispatchEvent(new KeyboardEvent("keydown", { key, ctrlKey: true })));
    const pasteButton = () => document.querySelector<HTMLButtonElement>('[aria-label^="Colar desenho"]')!;
    await click(rows()[0]);
    for (const d of (await api.listDrawings("bitcoin")) ?? []) await api.deleteDrawing(d.id);
    await act(async () => root.unmount());
    const again = await mount();
    await click(rows()[0]);
    expect(pasteButton().disabled).toBe(true);
    await press("v");
    expect(at("drawings")).toBe("");

    await click(document.querySelector('[aria-label="Linha horizontal"]'));
    await click(chart());
    await press("c");
    await press("v");
    await click(pasteButton());
    // Each copy beside the one before, and each paste undone on its own.
    expect(at("prices")).toBe("80000 80024 80048");
    await press("z");
    expect(at("prices")).toBe("80000 80024");
    await vi.waitFor(async () => {
      const saved = await api.listDrawings("bitcoin");
      // Another test's chart, still on the page, may have brought its own back.
      const lines = saved.filter((d) => d.tool === "horizontal_line");
      expect(new Set(lines.map((d) => d.id)).size).toBe(2);
      expect(lines).toHaveLength(2);
    });

    expect(at("log")).toBe("false");
    await click(
      Array.from(document.querySelectorAll(".chart-bar button")).find((b) => b.textContent === "Log")!,
    );
    expect(at("log")).toBe("true");

    await act(async () => again.unmount());
    await mount();
    await click(rows()[1]);
    expect(at("log")).toBe("true");
    expect(at("drawings")).toBe("");
    await press("v");
    expect(at("drawings")).toMatch(/^horizontal_line@(?!bitcoin)/);
    // In the middle of the chart, whatever the price of the other coin.
    expect(at("prices")).toBe("500000");
    localStorage.clear();
  });

  it("edits the properties of a drawing and of an indicator", async () => {
    localStorage.clear();
    await mount();
    await click(document.querySelector("table.positions tbody tr.clickable"));
    const chart = () => document.querySelector(".chart-wrap [data-drawings]")!;
    const edit = () =>
      act(async () => void chart().dispatchEvent(new MouseEvent("contextmenu", { bubbles: true })));
    const dialog = () => document.querySelector('[role="dialog"]')!;
    const save = async () => {
      await click(Array.from(dialog().querySelectorAll("button")).find((b) => b.textContent === "Salvar"));
      await flush();
    };
    const pick = (el: Element, value: string) =>
      act(async () => {
        (el as HTMLSelectElement).value = value;
        el.dispatchEvent(new Event("change", { bubbles: true }));
      });

    await click(byText("Médias"));
    await edit();
    expect(dialog().textContent).toContain("Médias móveis");
    await click(dialog().querySelector('[aria-label="Cor 1 #16c784"]'));
    await pick(dialog().querySelectorAll("select")[0], "3");
    await save();
    expect((await api.getChartIndicators()).MA).toEqual({
      on: true,
      params: [20, 50, 200],
      colors: ["#16c784", "#3d8bfd", "#e11d74"],
      width: 3,
    });

    await click(document.querySelector('[aria-label="Linha horizontal"]'));
    await click(chart());
    await edit();
    expect(dialog().querySelectorAll('input[type="number"]')).toHaveLength(1);
    await type(dialog().querySelector('input[type="number"]'), "");
    expect(dialog().querySelector<HTMLButtonElement>(".btn.primary")!.disabled).toBe(true);
    await type(dialog().querySelector('input[type="number"]'), "90000.5");
    await pick(dialog().querySelectorAll("select")[1], "dashed");
    await save();
    expect(document.querySelector('[role="dialog"]')).toBeNull();
    expect((await api.listDrawings("bitcoin"))[0]).toMatchObject({
      points: [{ t: "2026-12-01T00:00:00.000Z", price: 90000.5 }],
      style: { ...DEFAULT_STYLE, dash: "dashed" },
    });
    localStorage.clear();
  });

  it("shows the leverage plan of the Aave position and saves a new target", async () => {
    await mount();
    await click(byText("Aave principal"));
    const card = () => document.querySelector('[aria-label="Alavancagem"]');
    // Mock market: collateral 32 000, debt 6 300 → 1,25x; target 1,2 → repay 32 000/1,2 − 25 700.
    expect(card()?.textContent).toContain("1,25x");
    expect(card()?.textContent).toContain("966,67");
    expect(card()?.textContent).toContain("Alavancagem real com a reserva");
    const [targetInput] = Array.from(card()!.querySelectorAll("input"));
    await type(targetInput, "1,5");
    expect(card()?.textContent).toContain("Dentro do alvo");
    await click(Array.from(card()!.querySelectorAll("button")).find((b) => b.textContent === "Salvar"));
    expect(document.body.textContent).toContain("Plano de alavancagem salvo");
  });

  it("opens the transaction sheet and wallet dialog", async () => {
    await mount();
    await click(byText("Nova transação"));
    expect(document.querySelector('[role="dialog"]')?.textContent).toContain("Adicionar transação");
    await click(document.querySelector(".modal-x"));
    await click(byText("Nova carteira"));
    expect(document.querySelector('[role="dialog"]')?.textContent).toContain("Nova carteira");
  });

  it("records a swap with the conversion suggested from market prices", async () => {
    await mount();
    await click(byText("Nova transação"));
    await click(Array.from(document.querySelectorAll('[role="tab"]')).find((b) => b.textContent === "Swap"));
    const [fromSet, toSet] = Array.from(document.querySelectorAll("fieldset"));
    await click(Array.from(fromSet.querySelectorAll(".chip")).find((c) => c.textContent?.includes("BTC")));
    await type(document.querySelector("#swap-qty-from"), "0,01");
    await click(Array.from(toSet.querySelectorAll(".chip")).find((c) => c.textContent?.includes("ETH")));
    await flush();
    const received = document.querySelector<HTMLInputElement>("#swap-qty-to");
    expect(received?.value).toMatch(/\d/);
    expect(document.querySelector(".sim-panel")?.textContent).toContain("1 BTC =");
    await click(byText("Salvar"));
    expect(document.body.textContent).toContain("Swap registrado");
  });
});
