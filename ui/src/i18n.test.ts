import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import en from "./locales/en";
import ptBR from "./locales/pt-BR";

function keys(o: object, prefix = ""): string[] {
  return Object.entries(o).flatMap(([k, v]) =>
    typeof v === "string" ? [prefix + k] : keys(v as object, `${prefix}${k}.`),
  );
}

function files(dir: string): string[] {
  return readdirSync(dir).flatMap((f) => {
    const p = join(dir, f);
    if (statSync(p).isDirectory()) return f === "bindings" || f === "mock" ? [] : files(p);
    return /\.tsx?$/.test(f) && !f.endsWith(".test.ts") ? [p] : [];
  });
}

describe("translations", () => {
  const pt = new Set(keys(ptBR));
  it("pt-BR and en have the same keys", () => {
    expect(keys(en).sort()).toEqual([...pt].sort());
  });
  it("every literal t() key used in the code exists", () => {
    const missing: string[] = [];
    for (const f of files(join(__dirname))) {
      const src = readFileSync(f, "utf8");
      for (const m of src.matchAll(/\bt\("([a-zA-Z0-9_.]+)"/g))
        // Plural keys (i18next) live as key_one / key_other.
        if (!pt.has(m[1]) && !pt.has(`${m[1]}_other`)) missing.push(`${f}: ${m[1]}`);
    }
    expect(missing).toEqual([]);
  });
});
