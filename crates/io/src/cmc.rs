//! CoinMarketCap portfolio export ("transaction history" CSV).
//!
//! Layout (one header line, then one quoted row per transaction, newest first):
//!
//! ```text
//! Date (UTC-3:00),Token,Type,Price (USD),Amount,Total value (USD),Fee,Fee Currency,Notes
//! ```
//!
//! The time zone and the price currency live only in the header; numbers use `,` for
//! thousands and `.` for decimals; a missing value is `--`. Only `buy` and `sell` rows are
//! imported, every other type is reported and skipped. The "portfolio overview" export is
//! recognised and refused with its own message.

use std::collections::BTreeMap;
use std::str::FromStr;

use chrono::{DateTime, FixedOffset, NaiveDateTime, TimeZone, Utc};
use portfolio_core::api::{CmcIgnored, CmcIssue};
use portfolio_core::model::{new_id, FundingSource, PriceSource, Transaction, TxOrigin, TxType};
use rust_decimal::Decimal;

/// One buy or sell row.
#[derive(Debug, Clone, PartialEq)]
pub struct CmcRow {
    pub line: u32,
    pub date: DateTime<Utc>,
    /// Upper-case ticker.
    pub symbol: String,
    pub tx_type: TxType,
    pub unit_price: Decimal,
    pub quantity: Decimal,
    pub fee: Decimal,
    pub fee_currency: Option<String>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct CmcFile {
    /// Oldest first.
    pub rows: Vec<CmcRow>,
    pub ignored: Vec<CmcIgnored>,
    pub errors: Vec<CmcIssue>,
    pub utc_offset: String,
    pub price_currency: String,
}

impl CmcFile {
    pub fn valid(&self) -> bool {
        self.errors.is_empty() && !self.rows.is_empty()
    }

    /// Symbols in the file, alphabetical.
    pub fn symbols(&self) -> Vec<String> {
        let mut s: Vec<String> = self.rows.iter().map(|r| r.symbol.clone()).collect();
        s.sort();
        s.dedup();
        s
    }

    pub fn rows_of<'a>(&'a self, symbol: &'a str) -> impl Iterator<Item = &'a CmcRow> + 'a {
        self.rows.iter().filter(move |r| r.symbol == symbol)
    }
}

impl CmcRow {
    pub fn to_transaction(&self, asset_id: &str, price_currency: &str) -> Transaction {
        Transaction {
            id: new_id(),
            asset_id: asset_id.into(),
            tx_type: self.tx_type,
            quantity: self.quantity,
            unit_price: Some(self.unit_price),
            price_source: PriceSource::User,
            price_currency: price_currency.to_uppercase(),
            fee: self.fee,
            fee_currency: self.fee_currency.clone(),
            funding_source: FundingSource::Own,
            borrow_round_id: None,
            transfer_id: None,
            swap_id: None,
            origin: Some(TxOrigin::Manual),
            defi_event_id: None,
            date: self.date,
            note: self.note.clone(),
        }
    }

    /// Same row already recorded (a second import of the same file).
    pub fn matches(&self, t: &Transaction) -> bool {
        t.tx_type == self.tx_type
            && t.date == self.date
            && t.quantity == self.quantity
            && t.unit_price == Some(self.unit_price)
    }
}

/// Portfolio name from the file name: CoinMarketCap saves `<name>_with_transaction_history.csv`,
/// and people rename it (`<name>_transactions.csv`). Without a known suffix, the whole stem.
pub fn portfolio_name(file_name: &str) -> Option<String> {
    let base = file_name.rsplit(['/', '\\']).next()?;
    let stem = base
        .rsplit_once('.')
        .filter(|(_, ext)| ext.eq_ignore_ascii_case("csv"))
        .map_or(base, |(s, _)| s);
    let name = [
        "_with_transaction_history",
        "_transaction_history",
        "_transactions",
        "_history",
    ]
    .iter()
    .find_map(|suf| stem.strip_suffix(suf))
    .unwrap_or(stem)
    .trim();
    (!name.is_empty()).then(|| name.to_string())
}

fn issue(line: u32, column: Option<&str>, code: &str, value: Option<&str>) -> CmcIssue {
    CmcIssue {
        line,
        column: column.map(String::from),
        code: code.into(),
        value: value.map(String::from),
    }
}

/// Splits CSV text into records (quoted fields may hold commas, `""` and line breaks).
/// Each record carries the line it starts on.
fn records(text: &str) -> Vec<(u32, Vec<String>)> {
    let mut out = vec![];
    let mut rec: Vec<String> = vec![];
    let mut field = String::new();
    let mut quoted = false;
    let mut line = 1u32;
    let mut start = 1u32;
    let mut chars = text.trim_start_matches('\u{feff}').chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    chars.next();
                    field.push('"');
                }
                '"' => quoted = false,
                '\n' => {
                    line += 1;
                    field.push(c);
                }
                _ => field.push(c),
            }
            continue;
        }
        match c {
            '"' => quoted = true,
            ',' => rec.push(std::mem::take(&mut field)),
            '\r' => {}
            '\n' => {
                rec.push(std::mem::take(&mut field));
                out.push((start, std::mem::take(&mut rec)));
                line += 1;
                start = line;
            }
            _ => field.push(c),
        }
    }
    if !field.is_empty() || !rec.is_empty() {
        rec.push(field);
        out.push((start, rec));
    }
    out.retain(|(_, r)| r.iter().any(|f| !f.trim().is_empty()));
    out
}

/// `UTC-3:00`, `UTC+5:30`, `UTC+0`, `UTC` → offset.
fn parse_offset(s: &str) -> Option<FixedOffset> {
    let rest = s
        .trim()
        .strip_prefix("UTC")
        .or_else(|| s.trim().strip_prefix("GMT"))?;
    if rest.is_empty() {
        return FixedOffset::east_opt(0);
    }
    let (sign, rest) = match rest.as_bytes()[0] {
        b'+' => (1, &rest[1..]),
        b'-' => (-1, &rest[1..]),
        _ => return None,
    };
    let (h, m) = rest.split_once(':').unwrap_or((rest, "0"));
    let h: i32 = h.parse().ok()?;
    let m: i32 = m.parse().ok()?;
    if h > 14 || m > 59 {
        return None;
    }
    FixedOffset::east_opt(sign * (h * 3600 + m * 60))
}

/// Text between the first `(` and the matching `)`, e.g. `Date (UTC-3:00)` → `UTC-3:00`.
fn in_parens(s: &str) -> Option<&str> {
    let a = s.find('(')?;
    let b = s[a..].find(')')? + a;
    Some(s[a + 1..b].trim())
}

/// `4,924.00` → 4924.00; empty or `--` → None; `Err` when not a number.
fn number(s: &str) -> Result<Option<Decimal>, ()> {
    let t: String = s
        .trim()
        .chars()
        .filter(|c| !matches!(c, ',' | '$' | ' '))
        .collect();
    if t.is_empty() || t == "--" || t == "-" {
        return Ok(None);
    }
    Decimal::from_str(&t)
        .or_else(|_| Decimal::from_scientific(&t))
        .map(|d| Some(d.normalize()))
        .map_err(|_| ())
}

fn parse_date(s: &str, tz: &FixedOffset) -> Option<DateTime<Utc>> {
    let s = s.trim();
    let naive = ["%Y-%m-%d %H:%M:%S", "%Y-%m-%d %H:%M", "%Y-%m-%dT%H:%M:%S"]
        .iter()
        .find_map(|f| NaiveDateTime::parse_from_str(s, f).ok())?;
    tz.from_local_datetime(&naive)
        .single()
        .map(|d| d.with_timezone(&Utc))
}

struct Columns {
    date: usize,
    token: usize,
    kind: usize,
    price: Option<usize>,
    amount: usize,
    total: Option<usize>,
    fee: Option<usize>,
    fee_currency: Option<usize>,
    notes: Option<usize>,
}

fn columns(header: &[String]) -> Result<Columns, Vec<CmcIssue>> {
    let find = |name: &str| {
        header.iter().position(|h| {
            let h = h.trim().to_lowercase();
            h == name || h.starts_with(&format!("{name} ("))
        })
    };
    let mut missing = vec![];
    let mut need = |name: &str, label: &str| {
        let p = find(name);
        if p.is_none() {
            missing.push(issue(1, Some(label), "missing_column", None));
        }
        p.unwrap_or(0)
    };
    let cols = Columns {
        date: need("date", "Date"),
        token: need("token", "Token"),
        kind: need("type", "Type"),
        amount: need("amount", "Amount"),
        price: find("price"),
        total: find("total value"),
        fee: find("fee"),
        fee_currency: find("fee currency"),
        notes: find("notes"),
    };
    if cols.price.is_none() && cols.total.is_none() {
        missing.push(issue(1, Some("Price"), "missing_column", None));
    }
    if missing.is_empty() {
        Ok(cols)
    } else {
        Err(missing)
    }
}

/// Parses the "transaction history" export. Never fails: problems end up in `errors`.
pub fn parse(text: &str) -> CmcFile {
    let mut file = CmcFile::default();
    let recs = records(text);
    let Some((_, header)) = recs.first() else {
        file.errors.push(issue(0, None, "empty", None));
        return file;
    };
    if header.first().is_some_and(|h| {
        h.trim().eq_ignore_ascii_case("last updated") || h.starts_with("Last updated")
    }) {
        file.errors.push(issue(0, None, "overview_file", None));
        return file;
    }
    let cols = match columns(header) {
        Ok(c) => c,
        Err(e) => {
            file.errors.push(issue(0, None, "not_history", None));
            file.errors.extend(e);
            return file;
        }
    };
    let date_header = header[cols.date].trim();
    file.utc_offset = in_parens(date_header).unwrap_or("UTC").to_string();
    let Some(tz) = parse_offset(&file.utc_offset) else {
        file.errors.push(issue(
            1,
            Some("Date"),
            "bad_timezone",
            Some(&file.utc_offset),
        ));
        return file;
    };
    let price_header = cols
        .price
        .or(cols.total)
        .map(|i| header[i].trim())
        .unwrap_or("");
    file.price_currency = in_parens(price_header).unwrap_or("USD").to_uppercase();
    if !portfolio_core::currency::is_valid_code(&file.price_currency) {
        file.errors.push(issue(
            1,
            Some("Price"),
            "bad_currency",
            Some(&file.price_currency),
        ));
        return file;
    }

    let mut ignored: BTreeMap<String, u32> = BTreeMap::new();
    for (line, rec) in recs.iter().skip(1) {
        let line = *line;
        let get = |i: usize| rec.get(i).map(|s| s.trim()).unwrap_or("");
        let opt = |i: Option<usize>| i.map(get).unwrap_or("");
        let kind = get(cols.kind).to_lowercase();
        let tx_type = match kind.as_str() {
            "buy" => TxType::Buy,
            "sell" => TxType::Sell,
            _ => {
                let label = if kind.is_empty() { "—".into() } else { kind };
                *ignored.entry(label).or_default() += 1;
                continue;
            }
        };
        let before = file.errors.len();
        let date = parse_date(get(cols.date), &tz);
        if date.is_none() {
            file.errors
                .push(issue(line, Some("Date"), "bad_date", Some(get(cols.date))));
        }
        let symbol = get(cols.token).to_uppercase();
        if symbol.is_empty() {
            file.errors
                .push(issue(line, Some("Token"), "missing_token", None));
        }
        let mut num = |i: Option<usize>, label: &str| match i.map(|i| number(get(i))) {
            None | Some(Ok(None)) => None,
            Some(Ok(Some(v))) => Some(v),
            Some(Err(())) => {
                file.errors
                    .push(issue(line, Some(label), "bad_number", Some(opt(i))));
                None
            }
        };
        let quantity = num(Some(cols.amount), "Amount");
        let price = num(cols.price, "Price");
        let total = num(cols.total, "Total value");
        let fee = num(cols.fee, "Fee").unwrap_or(Decimal::ZERO);
        if file.errors.len() > before {
            continue;
        }
        let quantity = match quantity {
            Some(q) if q > Decimal::ZERO => q,
            _ => {
                file.errors.push(issue(
                    line,
                    Some("Amount"),
                    "bad_amount",
                    Some(get(cols.amount)),
                ));
                continue;
            }
        };
        let unit_price = price.or_else(|| total.map(|t| t / quantity));
        let Some(unit_price) = unit_price.filter(|p| *p >= Decimal::ZERO) else {
            file.errors
                .push(issue(line, Some("Price"), "missing_price", None));
            continue;
        };
        if fee < Decimal::ZERO {
            file.errors
                .push(issue(line, Some("Fee"), "bad_number", Some(opt(cols.fee))));
            continue;
        }
        let fee_currency = Some(opt(cols.fee_currency).to_uppercase())
            .filter(|c| !c.is_empty() && c != "--")
            .or_else(|| (!fee.is_zero()).then(|| file.price_currency.clone()));
        let note = Some(opt(cols.notes).to_string()).filter(|n| !n.is_empty() && n != "--");
        file.rows.push(CmcRow {
            line,
            date: date.expect("checked above"),
            symbol,
            tx_type,
            unit_price: unit_price.normalize(),
            quantity,
            fee,
            fee_currency,
            note,
        });
    }
    // The export is newest first; the cost engine and the preview want oldest first.
    file.rows
        .sort_by_key(|r| (r.date, std::cmp::Reverse(r.line)));
    file.ignored = ignored
        .into_iter()
        .map(|(kind, count)| CmcIgnored { kind, count })
        .collect();
    if file.rows.is_empty() && file.errors.is_empty() {
        file.errors.push(issue(0, None, "no_transactions", None));
    }
    file
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal_macros::dec;

    // Made-up values in the layout of a real export.
    const HISTORY: &str = "Date (UTC-3:00),Token,Type,Price (USD),Amount,Total value (USD),Fee,Fee Currency,Notes\n\
\"2025-03-02 10:00:00\",\"FOO\",\"sell\",\"2.50\",\"1,000.00\",\"2,500.00\",\"--\",\"\",\"\"\n\
\"2025-02-01 09:30:00\",\"BAR\",\"transfer\",\"1\",\"5\",\"5\",\"--\",\"\",\"\"\n\
\"2025-01-15 21:05:00\",\"foo\",\"buy\",\"2.00\",\"1,500.50\",\"3,001.00\",\"1.5\",\"\",\"first, \"\"quoted\"\" note\"\n\
\"2025-01-10 08:00:00\",\"BAR\",\"buy\",\"--\",\"4\",\"10.00\",\"0.01\",\"BAR\",\"\"\n";

    #[test]
    fn parses_history_export() {
        let f = parse(HISTORY);
        assert!(f.valid(), "{:?}", f.errors);
        assert_eq!(f.utc_offset, "UTC-3:00");
        assert_eq!(f.price_currency, "USD");
        assert_eq!(f.rows.len(), 3);
        assert_eq!(f.symbols(), vec!["BAR", "FOO"]);
        assert_eq!(
            f.ignored,
            vec![CmcIgnored {
                kind: "transfer".into(),
                count: 1
            }]
        );
        // Oldest first, local time converted to UTC.
        let bar = &f.rows[0];
        assert_eq!(bar.symbol, "BAR");
        assert_eq!(bar.date.to_rfc3339(), "2025-01-10T11:00:00+00:00");
        assert_eq!(bar.unit_price, dec!(2.5), "price from total / amount");
        assert_eq!(bar.fee_currency.as_deref(), Some("BAR"));
        let buy = &f.rows[1];
        assert_eq!(buy.quantity, dec!(1500.5));
        assert_eq!(buy.fee, dec!(1.5));
        assert_eq!(buy.fee_currency.as_deref(), Some("USD"));
        assert_eq!(buy.note.as_deref(), Some("first, \"quoted\" note"));
        let sell = &f.rows[2];
        assert_eq!(sell.tx_type, TxType::Sell);
        assert_eq!(sell.fee, Decimal::ZERO);
        assert_eq!(sell.fee_currency, None);
        assert_eq!(sell.line, 2);
    }

    #[test]
    fn row_to_transaction_and_duplicate_match() {
        let f = parse(HISTORY);
        let r = &f.rows[1];
        let t = r.to_transaction("asset-1", &f.price_currency);
        assert!(t.validate().is_ok());
        assert_eq!(t.price_currency, "USD");
        assert_eq!(t.unit_price, Some(dec!(2)));
        assert!(r.matches(&t));
        assert!(!f.rows[2].matches(&t));
    }

    #[test]
    fn other_time_zones_and_crlf() {
        let text = "Date (UTC+5:30),Token,Type,Price (USD),Amount,Total value (USD),Fee,Fee Currency,Notes\r\n\
\"2025-01-01 05:30:00\",\"BTC\",\"buy\",\"40,000\",\"0.001\",\"40\",\"--\",\"\",\"\"\r\n";
        let f = parse(text);
        assert!(f.valid(), "{:?}", f.errors);
        assert_eq!(f.rows[0].date.to_rfc3339(), "2025-01-01T00:00:00+00:00");
        assert_eq!(parse_offset("UTC").unwrap().local_minus_utc(), 0);
        assert_eq!(parse_offset("UTC-3").unwrap().local_minus_utc(), -3 * 3600);
        assert!(parse_offset("UTC+99:00").is_none());
    }

    #[test]
    fn overview_export_is_refused() {
        let text = "\"Last updated (UTC-3:00)\",\"2025-01-01 00:00:00\"\n\"Currency\",\"USD\"\n\nAssets\n\"Name\",\"Price (USD)\"\n\"FOO\",\"1\"\n";
        let f = parse(text);
        assert!(!f.valid());
        assert_eq!(f.errors[0].code, "overview_file");
    }

    #[test]
    fn bad_rows_are_reported_with_their_line() {
        let text = "Date (UTC-3:00),Token,Type,Price (USD),Amount,Total value (USD),Fee,Fee Currency,Notes\n\
\"2025-01-01 10:00:00\",\"FOO\",\"buy\",\"abc\",\"1\",\"1\",\"--\",\"\",\"\"\n\
\"yesterday\",\"FOO\",\"buy\",\"1\",\"1\",\"1\",\"--\",\"\",\"\"\n\
\"2025-01-01 10:00:00\",\"FOO\",\"sell\",\"1\",\"0\",\"0\",\"--\",\"\",\"\"\n\
\"2025-01-01 10:00:00\",\"FOO\",\"buy\",\"--\",\"1\",\"--\",\"--\",\"\",\"\"\n";
        let f = parse(text);
        assert!(!f.valid());
        let codes: Vec<(u32, &str)> = f.errors.iter().map(|e| (e.line, e.code.as_str())).collect();
        assert_eq!(
            codes,
            vec![
                (2, "bad_number"),
                (3, "bad_date"),
                (4, "bad_amount"),
                (5, "missing_price")
            ]
        );
    }

    #[test]
    fn unrelated_csv_and_empty_file() {
        let f = parse("a,b,c\n1,2,3\n");
        assert_eq!(f.errors[0].code, "not_history");
        assert_eq!(parse("").errors[0].code, "empty");
        let only_ignored = "Date (UTC),Token,Type,Price (USD),Amount\n\"2025-01-01 00:00:00\",\"X\",\"transfer\",\"1\",\"1\"\n";
        assert_eq!(parse(only_ignored).errors[0].code, "no_transactions");
    }

    #[test]
    fn portfolio_name_from_file_name() {
        assert_eq!(
            portfolio_name("/Users/x/Desktop/Long term_with_transaction_history.csv").as_deref(),
            Some("Long term")
        );
        assert_eq!(
            portfolio_name("C:\\a\\Main_with_transaction_history.csv").as_deref(),
            Some("Main")
        );
        assert_eq!(
            portfolio_name("/x/Savings_transactions.CSV").as_deref(),
            Some("Savings")
        );
        assert_eq!(portfolio_name("export.csv").as_deref(), Some("export"));
        assert_eq!(portfolio_name(".csv"), None);
    }
}
