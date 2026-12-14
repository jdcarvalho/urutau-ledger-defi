import { useState } from "react";
import { useTranslation } from "react-i18next";
import { api } from "../api";
import type { DefiAccount } from "../bindings/DefiAccount";
import { Modal } from "../components/Modal";
import { UnitChips } from "../components/UnitChips";
import { errorText } from "../errors";
import { confirmAction } from "../files";
import { useApp } from "../store";

export const CHAINS = ["ethereum", "arbitrum", "base", "polygon", "optimism"] as const;
const ADDR = /^0x[0-9a-fA-F]{40}$/;
const ENS = /^[a-z0-9-]+(\.[a-z0-9-]+)*\.eth$/i;

export function DefiAccountDialog({ account }: { account: DefiAccount | null }) {
  const { t } = useTranslation();
  const { state, closeDialog, reload, navigate, toast, run, route } = useApp();
  const [address, setAddress] = useState(account?.ens ?? account?.address ?? "");
  const [label, setLabel] = useState(account?.label ?? "");
  const [chains, setChains] = useState<string[]>(account?.chains ?? ["ethereum"]);
  const [units, setUnits] = useState<string[]>(account?.displayUnits ?? ["BTC", "ETH", "USD"]);
  const [busy, setBusy] = useState(false);
  const [probing, setProbing] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const addrOk = ADDR.test(address.trim()) || ENS.test(address.trim());

  // One account per network: a network this address already has an account for is taken.
  const typed = address.trim().toLowerCase();
  const isTyped = (a: DefiAccount) => a.address.toLowerCase() === typed || a.ens?.toLowerCase() === typed;
  const taken = (c: string) =>
    (state?.defiAccounts ?? []).some((a) => a.id !== account?.id && isTyped(a) && a.chains.includes(c));
  const picked = CHAINS.filter((c) => chains.includes(c) && !taken(c));
  const valid = addrOk && picked.length > 0 && units.length > 0;
  const chainName = (c: string) => t(`defi.chainNames.${c}`, c);

  const save = async () => {
    const current = account?.chains[0];
    // The edited account keeps its network while it stays checked; the others become new accounts.
    const own = current && picked.includes(current as (typeof CHAINS)[number]) ? current : picked[0];
    const extra = picked.filter((c) => c !== own);
    const name = label.trim() || address.trim();
    // "Aave principal · Ethereum" → "Aave principal", to name the new accounts.
    const base = current ? name.replace(` · ${chainName(current)}`, "") : name;
    const moved = !!account && (own !== current || (!isTyped(account) && address.trim() !== account.address));
    if (moved && !(await confirmAction(t("defi.resetConfirm")))) return;
    setBusy(true);
    setError(null);
    try {
      // A new position (new account, or another address/network) starts by checking what is
      // there: empty with earlier transactions → the user picks full history or a cutoff at now.
      const fresh = !account || moved;
      const skip: Record<string, boolean> = {};
      setProbing(true);
      try {
        for (const c of fresh ? [own, ...extra] : extra) {
          const p = await api.probeDefiAccount(address.trim(), [c]);
          if (!p.hasPosition && p.hasHistory)
            skip[c] = !(await confirmAction(t("defi.pastHistoryAsk", { chain: chainName(c) }), {
              ok: t("defi.pastHistoryYes"),
              cancel: t("defi.pastHistoryNo"),
              kind: "info",
            }));
        }
      } finally {
        setProbing(false);
      }
      const saved = [
        await api.saveDefiAccount({
          id: account?.id ?? null,
          address: address.trim(),
          label: !account && extra.length > 0 ? `${base} · ${chainName(own)}` : name,
          chains: [own],
          displayUnits: units,
          skipPastHistory: !!skip[own],
        }),
      ];
      for (const c of extra) {
        saved.push(
          await api.saveDefiAccount({
            id: null,
            address: address.trim(),
            label: `${base} · ${chainName(c)}`,
            chains: [c],
            displayUnits: units,
            skipPastHistory: !!skip[c],
          }),
        );
      }
      await reload();
      closeDialog();
      navigate({ kind: "defi", accountId: saved[0].id });
      // Always read again: an edited account may point to another address or network.
      for (const acc of saved) {
        const r = await api.syncDefi(acc.id).catch((e) => {
          toast(errorText(e), "error");
          return null;
        });
        if (r?.errorCode)
          toast(errorText({ code: r.errorCode, message: r.errorMessage ?? r.errorCode }), "error");
      }
      await reload();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  const remove = async () => {
    if (!account || !(await confirmAction(t("common.deleteConfirm", { name: account.label })))) return;
    const ok = await run(() => api.deleteDefiAccount(account.id).then(() => true), t("defi.deleted"));
    if (ok) {
      if (route.kind === "defi") navigate({ kind: "portfolio", walletId: null });
      await reload();
      closeDialog();
    }
  };

  return (
    <Modal
      title={account ? t("defi.editTitle") : t("defi.addTitle")}
      onClose={closeDialog}
      footer={
        <>
          {account && (
            <button className="btn danger" onClick={() => void remove()}>
              {t("common.delete")}
            </button>
          )}
          {error && (
            <span className="error-text" role="alert">
              {error}
            </span>
          )}
          <span className="grow" />
          <button className="btn" onClick={closeDialog}>
            {t("common.cancel")}
          </button>
          <button className="btn primary" disabled={!valid || busy} onClick={() => void save()}>
            {probing ? t("defi.probing") : busy ? t("common.saving") : t("common.save")}
          </button>
        </>
      }
    >
      <form
        className="form"
        onSubmit={(e) => {
          e.preventDefault();
          if (valid) void save();
        }}
      >
        <label className="field">
          <span>{t("defi.address")}</span>
          <input
            className="input mono"
            value={address}
            onChange={(e) => setAddress(e.target.value)}
            placeholder="0x… / nome.eth"
            spellCheck={false}
            aria-invalid={address.trim() !== "" && !addrOk}
          />
          <small className={address.trim() !== "" && !addrOk ? "error-text" : "muted"}>
            {address.trim() !== "" && !addrOk ? t("errors.defi.invalid_address") : t("defi.addressHint")}
          </small>
        </label>
        <label className="field">
          <span>{t("defi.label")}</span>
          <input
            className="input"
            value={label}
            onChange={(e) => setLabel(e.target.value)}
            placeholder="Aave principal"
          />
        </label>
        <fieldset className="field">
          <legend>{t("defi.chains")}</legend>
          <div className="chips">
            {CHAINS.map((c) => (
              <label key={c} className="check chip" title={taken(c) ? t("defi.chainTaken") : undefined}>
                <input
                  type="checkbox"
                  disabled={taken(c)}
                  checked={chains.includes(c) && !taken(c)}
                  onChange={(e) =>
                    setChains((cs) => (e.target.checked ? [...cs, c] : cs.filter((x) => x !== c)))
                  }
                />
                {t(`defi.chainNames.${c}`)}
              </label>
            ))}
          </div>
          <small className="muted">{t("defi.oneChainHint")}</small>
        </fieldset>
        <fieldset className="field">
          <legend>{t("defi.displayUnits")}</legend>
          <UnitChips value={units} onChange={setUnits} />
        </fieldset>
      </form>
    </Modal>
  );
}
