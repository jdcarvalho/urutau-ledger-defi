use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct Settings {
    pub base_currency: String,
    /// coingecko | coinmarketcap
    pub provider: String,
    /// 0 = off, 5, 15 or 60.
    pub auto_refresh_minutes: u32,
    /// system | light | dark
    pub theme: String,
    /// pt-BR | en
    pub language: String,
    /// Units the total balance is shown in, e.g. ["BRL", "USD", "BTC", "ETH"].
    pub display_units: Vec<String>,
    #[ts(type = "string")]
    pub health_factor_alert: Decimal,
    /// Notify through the operating system when a health factor falls below the limit. Reads the
    /// positions every 15 minutes with the app open, even with auto-refresh off.
    pub health_factor_notify: bool,
    /// chain slug → RPC URL
    pub rpc_urls: std::collections::BTreeMap<String, String>,
    pub hide_small_balances: bool,
    /// Small balance threshold in the base currency.
    #[ts(type = "string")]
    pub small_balance_threshold: Decimal,
    pub privacy_mode: bool,
    /// Rebalancing notifications through the operating system (RF8.6).
    pub notifications: bool,
    /// Ask for the system authentication (fingerprint, Touch ID, Windows Hello or password)
    /// to show the app.
    pub app_lock: bool,
    /// Minutes away (window hidden or in the background) before asking again. 0 = always.
    pub app_lock_grace_minutes: u32,
    /// The first-run setup (language, currency, theme, lock) was done. Settings saved before it
    /// existed count as done: only a fresh install sees the setup.
    #[serde(default = "already_onboarded")]
    pub onboarded: bool,
    /// Look for a newer release on GitHub now and then (only the app version is sent).
    pub check_updates: bool,
    /// Brazilian income tax report. `None` = automatic (BRL, Portuguese or a Brazilian time zone).
    pub tax_report: Option<bool>,
    /// In the tax report, self-custody follows the foreign rule (Law 14,754) instead of the
    /// national one. The sources disagree: the user decides with an accountant.
    pub tax_self_custody_foreign: bool,
}

fn already_onboarded() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            base_currency: "BRL".into(),
            provider: "coingecko".into(),
            auto_refresh_minutes: 0,
            theme: "system".into(),
            language: "en".into(),
            display_units: vec!["BRL".into(), "USD".into(), "BTC".into()],
            health_factor_alert: Decimal::new(15, 1),
            health_factor_notify: true,
            rpc_urls: Default::default(),
            hide_small_balances: false,
            small_balance_threshold: Decimal::ONE,
            privacy_mode: false,
            notifications: true,
            app_lock: false,
            app_lock_grace_minutes: 1,
            onboarded: false,
            check_updates: true,
            tax_report: None,
            tax_self_custody_foreign: false,
        }
    }
}

impl Settings {
    pub fn validate(&self) -> crate::CoreResult<()> {
        use crate::CoreError;
        if !crate::currency::is_fiat(&self.base_currency) {
            return Err(CoreError::validation(
                "baseCurrency",
                "settings.invalid_currency",
            ));
        }
        if ![0, 5, 15, 60].contains(&self.auto_refresh_minutes) {
            return Err(CoreError::validation(
                "autoRefreshMinutes",
                "settings.invalid_interval",
            ));
        }
        if !["coingecko", "coinmarketcap"].contains(&self.provider.as_str()) {
            return Err(CoreError::validation(
                "provider",
                "settings.invalid_provider",
            ));
        }
        if self.health_factor_alert < Decimal::ONE {
            return Err(CoreError::validation(
                "healthFactorAlert",
                "settings.hf_min",
            ));
        }
        if self.app_lock_grace_minutes > 1440 {
            return Err(CoreError::validation(
                "appLockGraceMinutes",
                "settings.invalid_lock_minutes",
            ));
        }
        for url in self.rpc_urls.values() {
            if !url.is_empty() && !url.starts_with("https://") {
                return Err(CoreError::validation("rpcUrls", "settings.https_only"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_a_fresh_install_sees_the_first_run_setup() {
        assert!(!super::Settings::default().onboarded);
        assert_eq!(super::Settings::default().language, "en");
        // Saved before the field existed: already set up.
        let old: super::Settings = serde_json::from_str(r#"{"language":"pt-BR"}"#).unwrap();
        assert!(old.onboarded);
        assert!(
            old.check_updates,
            "update check on for existing installs too"
        );
        assert_eq!(old.language, "pt-BR");
    }
}
