//! Currency codes and stablecoin defaults.

/// Fiat currencies supported as base / display currency.
pub const FIAT: &[&str] = &[
    "BRL", "USD", "EUR", "GBP", "JPY", "CAD", "AUD", "CHF", "ARS", "MXN",
];

/// Assets counted as cash by default (RF8.2).
pub const DEFAULT_STABLECOINS: &[&str] = &["USDT", "USDC", "DAI", "FDUSD", "USDE", "PYUSD", "BRZ"];

pub fn is_fiat(code: &str) -> bool {
    FIAT.iter().any(|c| c.eq_ignore_ascii_case(code))
}

pub fn is_stablecoin(symbol: &str) -> bool {
    DEFAULT_STABLECOINS
        .iter()
        .any(|c| c.eq_ignore_ascii_case(symbol))
}

/// ISO 4217 code or an asset symbol: 2–12 alphanumeric characters.
pub fn is_valid_code(code: &str) -> bool {
    (2..=12).contains(&code.len()) && code.chars().all(|c| c.is_ascii_alphanumeric())
}

/// Reference currency of a stablecoin. Valuation uses the market quote, so a depeg shows up;
/// parity with this currency is only the fallback when there is no quote.
pub fn stablecoin_peg(symbol: &str) -> Option<&'static str> {
    match symbol.trim().to_uppercase().as_str() {
        "USDT" | "USDC" | "USDC.E" | "USDBC" | "DAI" | "FDUSD" | "USDE" | "PYUSD" | "TUSD"
        | "USDP" | "GUSD" | "USDS" | "LUSD" | "CRVUSD" | "FRAX" | "GHO" | "RLUSD" | "SUSD"
        | "USD0" | "USDD" | "BUSD" => Some("USD"),
        "BRZ" | "BRLA" => Some("BRL"),
        "EURC" | "EURS" | "EURT" => Some("EUR"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pegs() {
        assert_eq!(stablecoin_peg("usdc"), Some("USD"));
        assert_eq!(stablecoin_peg("USDT"), Some("USD"));
        assert_eq!(stablecoin_peg("DAI"), Some("USD"));
        assert_eq!(stablecoin_peg("BRZ"), Some("BRL"));
        assert_eq!(stablecoin_peg("BTC"), None);
    }
}
