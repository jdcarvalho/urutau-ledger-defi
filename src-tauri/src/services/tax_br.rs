//! Brazilian income tax report: loads the data, the PTAX rates it needs
//! (cached per currency and year) and runs the pure engine in `portfolio_core::tax_br`.

use chrono::{Datelike, Duration, NaiveDate, Utc};
use portfolio_core::currency::{is_fiat, stablecoin_peg};
use portfolio_core::model::TaxRegime;
use portfolio_core::tax_br::{
    brazil_day, fmt_br, needed_rates, report, RateTable, TaxInput, TaxReportBr, TaxTreatment,
    MONTHLY_EXEMPTION_BRL, RATE_LOOKBACK_DAYS,
};
use portfolio_quotes::Ptax;
use portfolio_store::Store;

use super::{coin_for_symbol, history_usd};
use crate::state::{CmdResult, Ctx};

/// A full past year has about 250 business days; fewer cached rows mean a partial download.
const MIN_ROWS_FULL_YEAR: usize = 240;

pub async fn tax_report_br(ctx: &Ctx, year: i32) -> CmdResult<TaxReportBr> {
    let (wallets, assets, transactions, settings, accounts, events, coin_ids) = {
        let s = ctx.store();
        let events = s.all_defi_events()?;
        let symbols: std::collections::BTreeSet<String> = events
            .iter()
            .flat_map(|e| [Some(e.asset.clone()), e.debt_asset.clone()])
            .flatten()
            .map(|x| x.trim().to_uppercase())
            .collect();
        let coin_ids: std::collections::HashMap<String, String> = symbols
            .into_iter()
            .filter_map(|sym| coin_for_symbol(&s, &sym).map(|c| (sym, c)))
            .collect();
        (
            s.wallets()?,
            s.assets()?,
            s.transactions()?,
            s.settings()?,
            s.defi_accounts()?,
            events,
            coin_ids,
        )
    };
    let input = TaxInput {
        year,
        wallets: &wallets,
        assets: &assets,
        transactions: &transactions,
        self_custody_foreign: settings.tax_self_custody_foreign,
        defi_accounts: &accounts,
        defi_events: &events,
        coin_ids: &coin_ids,
    };
    let needed = needed_rates(&input);
    let mut table = RateTable::default();
    let mut fiat: std::collections::BTreeMap<String, NaiveDate> = Default::default();
    let mut need_fiat = |code: &str, day: NaiveDate| {
        let e = fiat.entry(code.to_string()).or_insert(day);
        if day < *e {
            *e = day;
        }
    };
    let mut crypto = vec![];
    for (code, days) in &needed {
        let first = *days.iter().next().expect("non-empty");
        if let Some(peg) = stablecoin_peg(code) {
            need_fiat(peg, first);
        } else if is_fiat(code) {
            need_fiat(code, first);
        } else {
            need_fiat("USD", first);
            crypto.push((code.clone(), days.clone()));
        }
    }
    let today = brazil_day(Utc::now());
    let last = NaiveDate::from_ymd_opt(year, 12, 31)
        .expect("valid year")
        .min(today);
    for (code, first) in &fiat {
        let from = *first - Duration::days(RATE_LOOKBACK_DAYS);
        ensure_ptax(ctx, code, from, last, today).await;
        let rows = ctx.store().ptax_between(code, from, last)?;
        for (d, b, s) in rows {
            table.add_ptax(code, d, b, s);
        }
    }
    for (code, days) in crypto {
        let coin = coin_ids
            .get(&code)
            .cloned()
            .or_else(|| coin_for_symbol(&ctx.store(), &code));
        let Some(coin) = coin else { continue };
        for day in days {
            if let Some(usd) = history_usd(ctx, &coin, Some(&code), day).await {
                table.add_coin_usd(&code, day, usd);
            }
        }
    }
    Ok(report(&input, &table))
}

fn regime_pt(r: TaxRegime) -> &'static str {
    match r {
        TaxRegime::ExchangeBr => "Exchange no Brasil",
        TaxRegime::ExchangeForeign => "Exchange no exterior",
        TaxRegime::SelfCustody => "Autocustódia",
        TaxRegime::Unset => "Não classificado",
        TaxRegime::Ignored => "Ignorada",
    }
}

const MONTHS_PT: [&str; 12] = [
    "Janeiro",
    "Fevereiro",
    "Março",
    "Abril",
    "Maio",
    "Junho",
    "Julho",
    "Agosto",
    "Setembro",
    "Outubro",
    "Novembro",
    "Dezembro",
];

/// CSV for spreadsheets set to Portuguese: `;` between fields, decimal comma.
pub fn to_csv(r: &TaxReportBr) -> String {
    fn field(s: &str) -> String {
        if s.contains([';', '"', '\n']) {
            format!("\"{}\"", s.replace('"', "\"\""))
        } else {
            s.to_string()
        }
    }
    let money = |v| fmt_br(v, 2, false);
    let qty = |v| fmt_br(v, 8, true);
    let mut out = String::new();
    let mut line = |cols: &[String]| {
        let row: Vec<String> = cols.iter().map(|c| field(c)).collect();
        out.push_str(&row.join(";"));
        out.push_str("\r\n");
    };
    let y = r.year;
    line(&[format!("Urutau — relatório de Imposto de Renda {y} (estimativa para conferência; não substitui um contador; regras de {})", r.rules_date)]);
    line(&[]);
    line(&[format!(
        "Bens e Direitos (grupo 08 — Criptoativos) em 31/12/{y}"
    )]);
    line(&[
        "Código".into(),
        "Ativo".into(),
        "Nome".into(),
        "Regime".into(),
        "Onde".into(),
        format!("Quantidade 31/12/{}", y - 1),
        format!("Situação 31/12/{} (R$)", y - 1),
        format!("Quantidade 31/12/{y}"),
        format!("Situação 31/12/{y} (R$)"),
        "Obrigatório".into(),
        "Discriminação".into(),
    ]);
    for h in &r.holdings {
        line(&[
            h.group_code.clone(),
            h.symbol.clone(),
            h.name.clone(),
            regime_pt(h.regime).into(),
            h.wallets.join(", "),
            qty(h.quantity_prev),
            money(h.cost_prev),
            qty(h.quantity),
            money(h.cost),
            if h.mandatory { "Sim" } else { "Não" }.into(),
            h.description.clone(),
        ]);
    }
    line(&[]);
    line(&["Resumo mensal".into()]);
    line(&[
        "Mês".into(),
        "Vendas nacionais (R$)".into(),
        "Ganho nacional (R$)".into(),
        format!(
            "Vendas acima de R$ {}",
            fmt_br(MONTHLY_EXEMPTION_BRL.into(), 0, false)
        ),
        "Vendas no exterior (R$)".into(),
        "Ganho no exterior (R$)".into(),
        "Operações DeCripto (R$)".into(),
        "Entregar DeCripto até".into(),
    ]);
    for m in &r.months {
        line(&[
            MONTHS_PT[(m.month - 1) as usize].into(),
            money(m.national_sales),
            money(m.national_gain),
            if m.over_exemption { "Sim" } else { "Não" }.into(),
            money(m.foreign_sales),
            money(m.foreign_gain),
            money(m.decripto_value),
            m.decripto_deadline
                .map(|d| d.format("%d/%m/%Y").to_string())
                .unwrap_or_default(),
        ]);
    }
    line(&[
        "Ganho anual no exterior (Lei 14.754)".into(),
        String::new(),
        String::new(),
        String::new(),
        String::new(),
        money(r.foreign_year_gain),
    ]);
    line(&[]);
    line(&["Alienações (vendas e swaps)".into()]);
    line(&[
        "Data".into(),
        "Ativo".into(),
        "Carteira".into(),
        "Regime".into(),
        "Regra".into(),
        "Quantidade".into(),
        "Valor de venda (R$)".into(),
        "Custo (R$)".into(),
        "Ganho (R$)".into(),
        "Swap".into(),
        "Liquidação".into(),
    ]);
    for d in &r.disposals {
        line(&[
            d.date.format("%d/%m/%Y").to_string(),
            d.symbol.clone(),
            d.wallet.clone(),
            regime_pt(d.regime).into(),
            match d.treatment {
                TaxTreatment::National => "Nacional",
                TaxTreatment::Foreign => "Exterior",
            }
            .into(),
            qty(d.quantity),
            money(d.sale_value),
            money(d.cost),
            money(d.gain),
            if d.swap { "Sim" } else { "Não" }.into(),
            if d.liquidation { "Sim" } else { "Não" }.into(),
        ]);
    }
    if !r.debts.is_empty() {
        line(&[]);
        line(&[format!("Dívidas e Ônus em 31/12/{y}")]);
        line(&[
            "Conta".into(),
            "Ativo".into(),
            format!("Quantidade 31/12/{}", y - 1),
            format!("Situação 31/12/{} (R$)", y - 1),
            format!("Quantidade 31/12/{y}"),
            format!("Situação 31/12/{y} (R$)"),
        ]);
        for d in &r.debts {
            let v = |x: Option<rust_decimal::Decimal>| x.map(money).unwrap_or_else(|| "?".into());
            line(&[
                d.account.clone(),
                d.symbol.clone(),
                qty(d.quantity_prev),
                v(d.value_prev),
                qty(d.quantity),
                v(d.value),
            ]);
        }
    }
    if !r.income.is_empty() {
        line(&[]);
        line(&["Rendimentos (juros recebidos na Aave)".into()]);
        line(&[
            "Data".into(),
            "Conta".into(),
            "Ativo".into(),
            "Quantidade".into(),
            "Valor (R$)".into(),
        ]);
        for i in &r.income {
            line(&[
                i.date.format("%d/%m/%Y").to_string(),
                i.account.clone(),
                i.symbol.clone(),
                qty(i.quantity),
                money(i.value),
            ]);
        }
        line(&[
            "Total".into(),
            String::new(),
            String::new(),
            String::new(),
            money(r.income_total),
        ]);
    }
    out
}

pub async fn export_tax_report_br(ctx: &Ctx, year: i32, path: &str) -> CmdResult<String> {
    if !path.to_lowercase().ends_with(".csv") {
        return Err(crate::state::CmdError::new("io.not_csv", "only .csv files"));
    }
    let r = tax_report_br(ctx, year).await?;
    // BOM so Excel opens the accents right.
    let content = format!("\u{feff}{}", to_csv(&r));
    std::fs::write(path, content)
        .map_err(|e| crate::state::CmdError::new("io.write_failed", e.to_string()))?;
    Ok(path.to_string())
}

/// Downloads, year by year, the PTAX quotes of `currency` missing from the cache. Network
/// failures are ignored: the report lists the days without a rate.
async fn ensure_ptax(ctx: &Ctx, currency: &str, from: NaiveDate, to: NaiveDate, today: NaiveDate) {
    let client = Ptax::new();
    for y in from.year()..=to.year() {
        let start = NaiveDate::from_ymd_opt(y, 1, 1).unwrap().max(from);
        let end = NaiveDate::from_ymd_opt(y, 12, 31).unwrap().min(to);
        if start > end {
            continue;
        }
        let cached = ctx
            .store()
            .ptax_between(currency, NaiveDate::from_ymd_opt(y, 1, 1).unwrap(), end)
            .unwrap_or_default();
        if is_complete(&cached, y, end, today) {
            continue;
        }
        let Ok(quotes) = client
            .series(currency, NaiveDate::from_ymd_opt(y, 1, 1).unwrap(), end)
            .await
        else {
            continue;
        };
        let rows: Vec<_> = quotes.into_iter().map(|q| (q.day, q.buy, q.sell)).collect();
        let _ = save(&ctx.store(), currency, &rows);
    }
}

fn save(
    store: &Store,
    currency: &str,
    rows: &[(NaiveDate, rust_decimal::Decimal, rust_decimal::Decimal)],
) -> portfolio_store::StoreResult<()> {
    store.save_ptax(currency, rows)
}

/// Whether the cache already covers a year up to `end`.
fn is_complete(
    cached: &[(NaiveDate, rust_decimal::Decimal, rust_decimal::Decimal)],
    year: i32,
    end: NaiveDate,
    today: NaiveDate,
) -> bool {
    let Some(last) = cached.last().map(|r| r.0) else {
        return false;
    };
    if year < today.year() {
        cached.len() >= MIN_ROWS_FULL_YEAR && last.month() == 12 && last.day() >= 20
    } else {
        // The current year: up to date when the last quote is from the last few days.
        (end - last).num_days() <= 4
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::Decimal;

    fn rows(from: NaiveDate, n: i64) -> Vec<(NaiveDate, Decimal, Decimal)> {
        (0..n)
            .map(|i| (from + Duration::days(i), Decimal::ONE, Decimal::ONE))
            .collect()
    }

    #[test]
    fn csv_uses_semicolons_and_decimal_commas() {
        use portfolio_core::tax_br::{TaxHolding, TaxMonth};
        let r = TaxReportBr {
            year: 2025,
            self_custody_foreign: false,
            holdings: vec![TaxHolding {
                asset_key: "bitcoin".into(),
                symbol: "BTC".into(),
                name: "Bitcoin".into(),
                regime: TaxRegime::SelfCustody,
                group_code: "01".into(),
                wallets: vec!["Cold".into()],
                quantity_prev: Decimal::ZERO,
                cost_prev: Decimal::ZERO,
                quantity: "0.5".parse().unwrap(),
                cost: "150000".parse().unwrap(),
                mandatory: true,
                description: "0,5 BTC; texto".into(),
            }],
            months: (1..=12)
                .map(|m| TaxMonth {
                    month: m,
                    national_sales: Decimal::ZERO,
                    national_gain: Decimal::ZERO,
                    over_exemption: false,
                    foreign_sales: Decimal::ZERO,
                    foreign_gain: Decimal::ZERO,
                    decripto_value: Decimal::ZERO,
                    decripto_required: false,
                    decripto_deadline: None,
                })
                .collect(),
            disposals: vec![],
            foreign_year_gain: Decimal::ZERO,
            debts: vec![],
            income: vec![],
            income_total: Decimal::ZERO,
            issues: vec![],
            years: vec![2025],
            rules_date: "2026-12-19".into(),
        };
        let csv = to_csv(&r);
        assert!(csv.contains(
            "01;BTC;Bitcoin;Autocustódia;Cold;0;0,00;0,5;150.000,00;Sim;\"0,5 BTC; texto\""
        ));
        assert!(csv.contains("Dezembro;0,00;0,00;Não;0,00;0,00;0,00;"));
    }

    #[test]
    fn cache_completeness() {
        let d = |y, m, d| NaiveDate::from_ymd_opt(y, m, d).unwrap();
        let today = d(2026, 12, 19);
        // Past year: needs most business days, up to late December.
        assert!(is_complete(
            &rows(d(2025, 1, 2), 364),
            2025,
            d(2025, 12, 31),
            today
        ));
        assert!(!is_complete(
            &rows(d(2025, 1, 2), 100),
            2025,
            d(2025, 12, 31),
            today
        ));
        assert!(!is_complete(&[], 2025, d(2025, 12, 31), today));
        // Current year: last quote within 4 days of the end.
        assert!(is_complete(
            &rows(d(2026, 12, 1), 17),
            2026,
            d(2026, 12, 19),
            today
        ));
        assert!(!is_complete(
            &rows(d(2026, 11, 1), 17),
            2026,
            d(2026, 12, 19),
            today
        ));
    }
}
