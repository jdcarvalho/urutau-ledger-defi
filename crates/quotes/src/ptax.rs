//! PTAX exchange rates from the Banco Central do Brasil (Olinda open data API, no key).
//! Only dates and currency codes are sent.

use chrono::NaiveDate;
use rust_decimal::Decimal;
use serde_json::Value;

use crate::num::dec;
use crate::{check, http_client, QuoteError, QuoteResult};

pub const BASE_URL: &str = "https://olinda.bcb.gov.br/olinda/servico/PTAX/versao/v1/odata";

/// One closing quote: BRL per unit of the currency.
#[derive(Debug, Clone, PartialEq)]
pub struct PtaxQuote {
    pub day: NaiveDate,
    pub buy: Decimal,
    pub sell: Decimal,
}

pub struct Ptax {
    base: String,
    client: reqwest::Client,
}

impl Default for Ptax {
    fn default() -> Self {
        Self::new()
    }
}

impl Ptax {
    pub fn new() -> Self {
        Self::with_base(BASE_URL.into())
    }

    pub fn with_base(base: String) -> Self {
        Ptax {
            base,
            client: http_client(),
        }
    }

    /// Closing quotes between two days (inclusive). Weekends and holidays have none.
    pub async fn series(
        &self,
        currency: &str,
        from: NaiveDate,
        to: NaiveDate,
    ) -> QuoteResult<Vec<PtaxQuote>> {
        let c = currency.to_uppercase();
        if c.len() != 3 || !c.chars().all(|ch| ch.is_ascii_alphabetic()) {
            return Err(QuoteError::NotSupported);
        }
        let fmt = |d: NaiveDate| d.format("%m-%d-%Y").to_string();
        let url = if c == "USD" {
            format!(
                "{}/CotacaoDolarPeriodo(dataInicial=@dataInicial,dataFinalCotacao=@dataFinalCotacao)\
                 ?@dataInicial='{}'&@dataFinalCotacao='{}'&$format=json\
                 &$select=cotacaoCompra,cotacaoVenda,dataHoraCotacao",
                self.base,
                fmt(from),
                fmt(to)
            )
        } else {
            format!(
                "{}/CotacaoMoedaPeriodo(moeda=@moeda,dataInicial=@dataInicial,dataFinalCotacao=@dataFinalCotacao)\
                 ?@moeda='{}'&@dataInicial='{}'&@dataFinalCotacao='{}'&$format=json\
                 &$select=cotacaoCompra,cotacaoVenda,dataHoraCotacao,tipoBoletim",
                self.base,
                c,
                fmt(from),
                fmt(to)
            )
        };
        let resp = check(self.client.get(url).send().await).await?;
        let body: Value = resp
            .json()
            .await
            .map_err(|e| QuoteError::Parse(e.to_string()))?;
        parse(&body)
    }
}

fn parse(body: &Value) -> QuoteResult<Vec<PtaxQuote>> {
    let rows = body
        .get("value")
        .and_then(Value::as_array)
        .ok_or_else(|| QuoteError::Parse("ptax: no value".into()))?;
    let mut out: Vec<PtaxQuote> = vec![];
    for r in rows {
        // Other currencies come with opening and intermediate bulletins: keep the closing one.
        if let Some(kind) = r.get("tipoBoletim").and_then(Value::as_str) {
            if kind != "Fechamento" {
                continue;
            }
        }
        let day = r
            .get("dataHoraCotacao")
            .and_then(Value::as_str)
            .and_then(|s| s.get(..10))
            .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok());
        let (Some(day), Some(buy), Some(sell)) = (
            day,
            r.get("cotacaoCompra").and_then(dec),
            r.get("cotacaoVenda").and_then(dec),
        ) else {
            continue;
        };
        out.retain(|q| q.day != day);
        out.push(PtaxQuote { day, buy, sell });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal_macros::dec;
    use serde_json::json;
    use wiremock::matchers::method;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[test]
    fn keeps_only_the_closing_bulletin() {
        let body = json!({"value": [
            {"cotacaoCompra": 6.2319, "cotacaoVenda": 6.2337, "dataHoraCotacao": "2025-12-01 10:11:50.24", "tipoBoletim": "Abertura"},
            {"cotacaoCompra": 6.2167, "cotacaoVenda": 6.2179, "dataHoraCotacao": "2025-12-01 13:07:36.236", "tipoBoletim": "Fechamento"}
        ]});
        let q = parse(&body).unwrap();
        assert_eq!(q.len(), 1);
        assert_eq!(q[0].buy, dec!(6.2167));
        assert_eq!(q[0].sell, dec!(6.2179));
    }

    #[tokio::test]
    async fn fetches_dollar_series() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"value": [
                {"cotacaoCompra": 5.3463, "cotacaoVenda": 5.3469, "dataHoraCotacao": "2025-12-01 13:07:36.236"},
                {"cotacaoCompra": 5.3459, "cotacaoVenda": 5.3465, "dataHoraCotacao": "2025-12-02 13:07:03.239"}
            ]})))
            .mount(&server)
            .await;
        let p = Ptax::with_base(server.uri());
        let d = |m, d| NaiveDate::from_ymd_opt(2025, m, d).unwrap();
        let q = p.series("usd", d(12, 1), d(12, 2)).await.unwrap();
        assert_eq!(q.len(), 2);
        assert_eq!(q[1].day, d(12, 2));
        assert_eq!(q[1].sell, dec!(5.3465));
        assert!(p.series("US$", d(12, 1), d(12, 2)).await.is_err());
    }

    /// Live call to the Banco Central (run with `--ignored`).
    #[tokio::test]
    #[ignore]
    async fn live_ptax() {
        let d = |m, d| NaiveDate::from_ymd_opt(2025, m, d).unwrap();
        let usd = Ptax::new().series("USD", d(12, 1), d(12, 5)).await.unwrap();
        assert_eq!(usd.len(), 5);
        let eur = Ptax::new().series("EUR", d(12, 1), d(12, 2)).await.unwrap();
        assert_eq!(eur.len(), 2);
        assert!(eur[0].sell > usd[0].sell);
    }
}
