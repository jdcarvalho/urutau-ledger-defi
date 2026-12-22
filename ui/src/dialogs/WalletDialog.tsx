import { useState } from "react";
import { useTranslation } from "react-i18next";
import { api } from "../api";
import type { TaxRegime } from "../bindings/TaxRegime";
import type { Wallet } from "../bindings/Wallet";
import { Modal } from "../components/Modal";
import { parseInput } from "../lib/decimal";
import { confirmAction } from "../files";
import { TAX_REGIMES, taxReportEnabled } from "../screens/TaxReport";
import { useApp } from "../store";

const COLORS = ["#F7931A", "#F0B90B", "#3861FB", "#16C784", "#9945FF", "#EA3943", "#00B3FF", "#888888"];

export function WalletDialog({ wallet }: { wallet: Wallet | null }) {
  const { t } = useTranslation();
  const { closeDialog, run, reload, state, settings, navigate, route } = useApp();
  const [name, setName] = useState(wallet?.name ?? "");
  const [color, setColor] = useState(wallet?.color ?? COLORS[(state?.wallets.length ?? 0) % COLORS.length]);
  const [icon, setIcon] = useState(wallet?.icon ?? "");
  const [description, setDescription] = useState(wallet?.description ?? "");
  const [archived, setArchived] = useState(wallet?.archived ?? false);
  const [exclude, setExclude] = useState(wallet?.excludeFromTotal ?? false);
  const [target, setTarget] = useState(wallet?.cashTargetPct ?? "");
  const [band, setBand] = useState(wallet?.rebalanceBandPct ?? "3");
  const [cashIds, setCashIds] = useState<string[]>(wallet?.cashAssetIds ?? []);
  const [missionOn, setMissionOn] = useState(!!wallet?.btcMission);
  const [missionTarget, setMissionTarget] = useState(wallet?.btcMission?.target ?? "1");
  const [missionStep, setMissionStep] = useState(wallet?.btcMission?.step ?? "0.1");
  const [regime, setRegime] = useState<TaxRegime>(wallet?.taxRegime ?? "unset");
  const [busy, setBusy] = useState(false);
  const assets = wallet ? (state?.assets ?? []).filter((a) => a.walletId === wallet.id) : [];

  const targetDec = target.trim() ? parseInput(target) : null;
  const bandDec = parseInput(band);
  const missionTargetDec = parseInput(missionTarget);
  const missionStepDec = parseInput(missionStep);
  const missionInvalid =
    missionOn &&
    (missionTargetDec === null ||
      missionStepDec === null ||
      Number(missionTargetDec) <= 0 ||
      Number(missionStepDec) <= 0 ||
      Number(missionStepDec) > Number(missionTargetDec) ||
      Number(missionTargetDec) / Number(missionStepDec) > 100);
  const invalid =
    !name.trim() || (target.trim() !== "" && targetDec === null) || bandDec === null || missionInvalid;

  const save = async () => {
    setBusy(true);
    const extras = {
      icon: icon.trim() || null,
      description: description.trim() || null,
      archived,
      excludeFromTotal: exclude,
      cashTargetPct: targetDec,
      rebalanceBandPct: bandDec ?? "3",
      cashAssetIds: cashIds,
      btcMission:
        missionOn && missionTargetDec && missionStepDec
          ? { target: missionTargetDec, step: missionStepDec }
          : null,
      taxRegime: regime,
    };
    const ok = await run(
      async () => {
        if (wallet) return api.updateWallet({ ...wallet, name: name.trim(), color, ...extras });
        const created = await api.createWallet({
          name: name.trim(),
          color,
          icon: extras.icon,
          description: extras.description,
        });
        const needsUpdate =
          exclude ||
          missionOn ||
          regime !== "unset" ||
          targetDec !== null ||
          (bandDec !== null && bandDec !== "3");
        const w = needsUpdate
          ? await api.updateWallet({ ...created, ...extras, cashAssetIds: created.cashAssetIds })
          : created;
        navigate({ kind: "portfolio", walletId: w.id });
        return w;
      },
      wallet ? t("wallet.saved") : t("wallet.created"),
    );
    setBusy(false);
    if (ok) {
      await reload();
      closeDialog();
    }
  };

  const remove = async () => {
    if (!wallet || !(await confirmAction(t("common.deleteConfirm", { name: wallet.name })))) return;
    const ok = await run(() => api.deleteWallet(wallet.id).then(() => true), t("wallet.deleted"));
    if (ok) {
      if (route.kind === "portfolio" && route.walletId === wallet.id)
        navigate({ kind: "portfolio", walletId: null });
      await reload();
      closeDialog();
    }
  };

  return (
    <Modal
      title={wallet ? t("wallet.editTitle") : t("wallet.newTitle")}
      onClose={closeDialog}
      footer={
        <>
          {wallet && (
            <button className="btn danger" onClick={() => void remove()}>
              {t("common.delete")}
            </button>
          )}
          <span className="grow" />
          <button className="btn" onClick={closeDialog}>
            {t("common.cancel")}
          </button>
          <button className="btn primary" disabled={invalid || busy} onClick={() => void save()}>
            {busy ? t("common.saving") : t("common.save")}
          </button>
        </>
      }
    >
      <form
        className="form"
        onSubmit={(e) => {
          e.preventDefault();
          if (!invalid) void save();
        }}
      >
        <label className="field">
          <span>{t("wallet.name")}</span>
          <input
            className="input"
            value={name}
            onChange={(e) => setName(e.target.value)}
            required
            maxLength={60}
          />
        </label>
        <div className="field-row">
          <fieldset className="field">
            <legend>{t("wallet.color")}</legend>
            <div className="swatches">
              {COLORS.map((c) => (
                <button
                  type="button"
                  key={c}
                  className={`swatch ${c === color ? "on" : ""}`}
                  style={{ background: c }}
                  aria-label={c}
                  aria-pressed={c === color}
                  onClick={() => setColor(c)}
                />
              ))}
              <input
                type="color"
                value={color}
                onChange={(e) => setColor(e.target.value)}
                aria-label={t("wallet.color")}
              />
            </div>
          </fieldset>
          <label className="field narrow">
            <span>{t("wallet.icon")}</span>
            <input className="input" value={icon} onChange={(e) => setIcon(e.target.value)} maxLength={4} />
          </label>
        </div>
        <label className="field">
          <span>
            {t("wallet.description")} <em className="muted">({t("common.optional")})</em>
          </span>
          <input className="input" value={description} onChange={(e) => setDescription(e.target.value)} />
        </label>
        <div className="field-row">
          <label className="field">
            <span>{t("wallet.cashTarget")}</span>
            <input
              className="input num"
              inputMode="decimal"
              value={target}
              onChange={(e) => setTarget(e.target.value)}
              aria-invalid={target.trim() !== "" && targetDec === null}
            />
            <small className="muted">{t("wallet.cashTargetHint")}</small>
          </label>
          <label className="field">
            <span>{t("wallet.band")}</span>
            <input
              className="input num"
              inputMode="decimal"
              value={band}
              onChange={(e) => setBand(e.target.value)}
              aria-invalid={bandDec === null}
            />
          </label>
        </div>
        {wallet && (
          <fieldset className="field">
            <legend>{t("wallet.cashAssets")}</legend>
            <small className="muted">{t("wallet.cashAssetsHint")}</small>
            {assets.length === 0 ? (
              <p className="muted">{t("wallet.noAssets")}</p>
            ) : (
              <div className="chips">
                {assets.map((a) => (
                  <label key={a.id} className="check chip">
                    <input
                      type="checkbox"
                      checked={cashIds.includes(a.id)}
                      onChange={(e) =>
                        setCashIds((ids) =>
                          e.target.checked ? [...ids, a.id] : ids.filter((x) => x !== a.id),
                        )
                      }
                    />
                    {a.symbol}
                  </label>
                ))}
              </div>
            )}
          </fieldset>
        )}
        <fieldset className="field mission-field">
          <label className="check">
            <input
              type="checkbox"
              checked={missionOn}
              onChange={(e) => {
                setMissionOn(e.target.checked);
                if (e.target.checked && !missionTarget.trim()) setMissionTarget("1");
              }}
            />
            <strong>{t("mission.enable")}</strong>
          </label>
          <small className="muted">{t("mission.enableHint")}</small>
          {missionOn && (
            <div className="field-row">
              <label className="field">
                <span>{t("mission.target")}</span>
                <input
                  className="input num"
                  inputMode="decimal"
                  value={missionTarget}
                  onChange={(e) => setMissionTarget(e.target.value)}
                  aria-invalid={missionTargetDec === null || Number(missionTargetDec) <= 0}
                />
              </label>
              <label className="field">
                <span>{t("mission.step")}</span>
                <input
                  className="input num"
                  inputMode="decimal"
                  value={missionStep}
                  onChange={(e) => setMissionStep(e.target.value)}
                  aria-invalid={missionInvalid}
                />
              </label>
            </div>
          )}
          {missionInvalid && <small className="error-text">{t("errors.wallet.mission_step")}</small>}
        </fieldset>
        {settings && taxReportEnabled(settings) && (
          <label className="field">
            <span>{t("tax.regime")}</span>
            <select className="input" value={regime} onChange={(e) => setRegime(e.target.value as TaxRegime)}>
              {TAX_REGIMES.map((r) => (
                <option key={r} value={r}>
                  {t(`tax.regimes.${r}`)}
                </option>
              ))}
            </select>
            <small className="muted">{t("tax.regimeHint")}</small>
          </label>
        )}
        <label className="check">
          <input type="checkbox" checked={exclude} onChange={(e) => setExclude(e.target.checked)} />
          {t("wallet.excludeFromTotal")} <small className="muted">— {t("wallet.excludeHint")}</small>
        </label>
        {wallet && (
          <label className="check">
            <input type="checkbox" checked={archived} onChange={(e) => setArchived(e.target.checked)} />
            {t("wallet.archive")}
          </label>
        )}
      </form>
    </Modal>
  );
}
