use super::*;
use chrono::TimeZone;
use portfolio_core::defi::{BorrowKind, Classification, DefiEventType};
use portfolio_core::model::{
    new_id, AssetKind, FundingSource, PriceSource, TaxRegime, TxOrigin, TxType,
};
use rust_decimal_macros::dec;

const PRD_EXAMPLE: &str = include_str!("../tests/prd_example.json");

fn populated_store() -> Store {
    let s = Store::in_memory().unwrap();
    let mut settings = Settings {
        display_units: vec!["BTC".into(), "ETH".into(), "USD".into()],
        ..Default::default()
    };
    settings
        .rpc_urls
        .insert("ethereum".into(), "https://rpc.example".into());
    s.save_settings(&settings).unwrap();
    let mut w = Wallet::new("Ledger", "#F7931A");
    w.icon = Some("vault".into());
    w.description = Some("Cold".into());
    w.cash_target_pct = Some(dec!(20));
    w.order = 1;
    w.tax_regime = TaxRegime::SelfCustody;
    let hold = Wallet::new("HOLD", "#000000");
    let btc = Asset {
        id: new_id(),
        wallet_id: w.id.clone(),
        kind: AssetKind::Crypto,
        coin_id: Some("bitcoin".into()),
        symbol: "BTC".into(),
        name: "Bitcoin".into(),
        image: Some("https://img/btc.png".into()),
        manual_price: None,
        manual_price_currency: None,
    };
    let cash = Asset {
        id: new_id(),
        wallet_id: w.id.clone(),
        kind: AssetKind::Fiat,
        coin_id: None,
        symbol: "BRL".into(),
        name: "Real".into(),
        image: None,
        manual_price: None,
        manual_price_currency: None,
    };
    let manual = Asset {
        id: new_id(),
        wallet_id: hold.id.clone(),
        kind: AssetKind::Manual,
        coin_id: None,
        symbol: "XYZ".into(),
        name: "Token X".into(),
        image: None,
        manual_price: Some(dec!(1.23456789)),
        manual_price_currency: Some("USD".into()),
    };
    w.cash_asset_ids = vec![cash.id.clone()];
    s.upsert_wallet(&w).unwrap();
    s.upsert_wallet(&hold).unwrap();
    for a in [&btc, &cash, &manual] {
        s.upsert_asset(a).unwrap();
    }
    let date = Utc.with_ymd_and_hms(2026, 3, 10, 12, 0, 0).unwrap();
    let t = |asset: &Asset, kind, q, p: Option<rust_decimal::Decimal>| Transaction {
        id: new_id(),
        asset_id: asset.id.clone(),
        tx_type: kind,
        quantity: q,
        unit_price: p,
        price_source: PriceSource::User,
        price_currency: "BRL".into(),
        fee: dec!(12.50),
        fee_currency: Some("BRL".into()),
        funding_source: FundingSource::Own,
        borrow_round_id: None,
        transfer_id: None,
        swap_id: None,
        origin: None,
        defi_event_id: None,
        date,
        note: Some("Compra mensal".into()),
    };
    let mut est = t(
        &btc,
        TxType::Buy,
        dec!(0.000000000000000001),
        Some(dec!(350000.00)),
    );
    est.price_source = PriceSource::MarketEstimate;
    est.funding_source = FundingSource::Leverage;
    est.borrow_round_id = Some("r-1".into());
    let mut orig = t(&manual, TxType::TransferIn, dec!(3), Some(dec!(1)));
    orig.origin = Some(TxOrigin::RealizedProfit);
    orig.transfer_id = Some("tr-1".into());
    orig.defi_event_id = Some("e-1".into());
    for tx in [
        t(&btc, TxType::Buy, dec!(0.05), Some(dec!(350000))),
        est,
        t(&cash, TxType::Adjustment, dec!(-5), None),
        orig,
    ] {
        s.upsert_transaction(&tx).unwrap();
    }
    let acc = DefiAccount {
        id: "d-1".into(),
        protocol: "aave-v3".into(),
        address: "0x5e7a0c1d9b3f24e86a1c0d4b7f92e3a8c6b1d0f4".into(),
        ens: Some("x.eth".into()),
        label: "Aave principal".into(),
        chains: vec!["ethereum".into(), "arbitrum".into()],
        display_units: vec!["BTC".into(), "USD".into()],
        last_synced_block: [("ethereum".to_string(), 26_564_963u64)].into(),
        last_synced_at: Some(date),
        history_start: None,
        target_leverage: None,
        reserve_usd: None,
    };
    s.upsert_defi_account(&acc).unwrap();
    let ev = DefiEvent {
        id: "e-1".into(),
        account_id: acc.id.clone(),
        chain: "ethereum".into(),
        market: "0x87870bca3f3fd6335c3f4ce8392d69350b4fa4e2".into(),
        tx_hash: "0xabc".into(),
        log_index: 1,
        event_type: DefiEventType::Withdraw,
        asset: "WBTC".into(),
        asset_address: Some("0x2260".into()),
        amount: dec!(0.03),
        value_usd_at_date: Some(dec!(4500.000001)),
        debt_asset: None,
        debt_amount: None,
        is_debt: false,
        date,
        classification: Classification::Withdrawal,
        reviewed: true,
        reason: None,
        note: Some("p/ HOLD".into()),
        borrow_round_id: None,
        destination_wallet_id: Some(hold.id.clone()),
        source_wallet_id: None,
        source_amount: None,
        ignored: false,
    };
    s.upsert_defi_event(&ev).unwrap();
    s.upsert_borrow_round(&BorrowRound {
        id: "r-1".into(),
        account_id: acc.id.clone(),
        kind: BorrowKind::Expense,
        reason: "despesa_pessoal".into(),
        note: Some("n".into()),
        event_ids: vec!["e-1".into()],
        linked_transaction_ids: vec!["x".into()],
    })
    .unwrap();
    s
}

fn without_time(mut f: PortfolioFile) -> PortfolioFile {
    f.exported_at = Utc.timestamp_opt(0, 0).unwrap();
    f
}

#[test]
fn prd_example_is_valid() {
    let (file, preview) = parse(PRD_EXAMPLE);
    assert!(preview.valid, "{:?}", preview.errors);
    assert_eq!(preview.schema_version, Some(1));
    assert_eq!(
        (
            preview.wallets,
            preview.assets,
            preview.transactions,
            preview.defi_accounts,
            preview.defi_events
        ),
        (1, 1, 1, 1, 2)
    );
    let file = file.unwrap();
    assert_eq!(
        file.wallets[0].assets[0].transactions[0].quantity,
        dec!(0.05)
    );
    let mut s = Store::in_memory().unwrap();
    apply(&mut s, &file, ImportMode::Replace).unwrap();
    assert_eq!(s.settings().unwrap().base_currency, "BRL");
    // The Bitcoin Mission survives the import.
    let mission = s.wallets().unwrap()[0].btc_mission.clone().unwrap();
    assert_eq!((mission.target, mission.step), (dec!(1), dec!(0.1)));
    assert_eq!(
        s.defi_events("d-0001").unwrap()[0].classification,
        Classification::OwnCapital
    );
}

#[test]
fn round_trip_preserves_every_field() {
    let src = populated_store();
    let exported = export(&src, "1.1.0", None).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("p.json");
    write_file(&path, &exported).unwrap();

    let (file, preview) = read_file(&path).unwrap();
    assert!(preview.valid, "{:?}", preview.errors);
    let mut dst = Store::in_memory().unwrap();
    apply(&mut dst, &file.unwrap(), ImportMode::Replace).unwrap();
    let again = export(&dst, "1.1.0", None).unwrap();
    assert_eq!(without_time(exported.clone()), without_time(again));

    // Entities equal one by one, including the parent ids restored on import.
    assert_eq!(src.wallets().unwrap(), dst.wallets().unwrap());
    let sorted_assets = |s: &Store| {
        let mut v = s.assets().unwrap();
        v.sort_by(|x, y| x.id.cmp(&y.id));
        v
    };
    assert_eq!(sorted_assets(&src), sorted_assets(&dst));
    let mut a = src.transactions().unwrap();
    let mut b = dst.transactions().unwrap();
    a.sort_by(|x, y| x.id.cmp(&y.id));
    b.sort_by(|x, y| x.id.cmp(&y.id));
    assert_eq!(a, b);
    assert_eq!(
        src.defi_events("d-1").unwrap(),
        dst.defi_events("d-1").unwrap()
    );
    assert_eq!(
        src.all_borrow_rounds().unwrap(),
        dst.all_borrow_rounds().unwrap()
    );
    assert_eq!(src.defi_accounts().unwrap(), dst.defi_accounts().unwrap());
    assert_eq!(src.settings().unwrap(), dst.settings().unwrap());
    // Full precision kept as strings.
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("\"0.000000000000000001\""));
    assert!(!text.contains("walletId"));
    assert!(text.contains("\"taxRegime\": \"self_custody\""));
}

#[test]
fn merge_updates_by_id_and_deletes_nothing() {
    let src = populated_store();
    let mut file = export(&src, "1", None).unwrap();
    let mut dst = Store::in_memory().unwrap();
    let local = Wallet::new("Local only", "#fff");
    dst.upsert_wallet(&local).unwrap();
    apply(&mut dst, &file, ImportMode::Merge).unwrap();
    file.wallets[0].wallet.name = "Renamed".into();
    apply(&mut dst, &file, ImportMode::Merge).unwrap();
    let names: Vec<String> = dst.wallets().unwrap().into_iter().map(|w| w.name).collect();
    assert!(names.contains(&"Local only".to_string()));
    assert!(names.contains(&"Renamed".to_string()));
    assert_eq!(dst.wallets().unwrap().len(), 3);
    assert_eq!(dst.transactions().unwrap().len(), 4);
}

#[test]
fn replace_removes_existing_data() {
    let src = populated_store();
    let file = export(&src, "1", Some(&src.wallets().unwrap()[1].id)).unwrap();
    assert!(file.defi_accounts.is_empty());
    let mut dst = populated_store();
    apply(&mut dst, &file, ImportMode::Replace).unwrap();
    assert_eq!(dst.wallets().unwrap().len(), 1);
    assert!(dst.defi_accounts().unwrap().is_empty());
}

#[test]
fn schema_errors_point_to_the_field() {
    let mut v: Value = serde_json::from_str(PRD_EXAMPLE).unwrap();
    v["wallets"][0]["assets"][0]["transactions"][0]["quantity"] = serde_json::json!(0.05);
    let (file, preview) = parse(&v.to_string());
    assert!(file.is_none());
    assert!(!preview.valid);
    assert!(
        preview
            .errors
            .iter()
            .any(|e| e.path == "wallets[0].assets[0].transactions[0].quantity"),
        "{:?}",
        preview.errors
    );
}

#[test]
fn domain_errors_point_to_the_field() {
    let mut v: Value = serde_json::from_str(PRD_EXAMPLE).unwrap();
    v["wallets"][0]["assets"][0]["transactions"][0]["quantity"] = serde_json::json!("0");
    let (_, preview) = parse(&v.to_string());
    assert_eq!(
        preview.errors[0].path,
        "wallets[0].assets[0].transactions[0].quantity"
    );
    assert_eq!(preview.errors[0].message, "tx.quantity_positive");
}

#[test]
fn rejects_bad_json_newer_versions_and_duplicates() {
    assert!(!parse("{ nope").1.valid);
    let mut v: Value = serde_json::from_str(PRD_EXAMPLE).unwrap();
    v["schemaVersion"] = serde_json::json!(99);
    assert_eq!(parse(&v.to_string()).1.errors[0].path, "schemaVersion");
    let mut v: Value = serde_json::from_str(PRD_EXAMPLE).unwrap();
    v["defiAccounts"][0]["events"][1]["id"] = serde_json::json!("e-0001");
    assert!(parse(&v.to_string())
        .1
        .errors
        .iter()
        .any(|e| e.message.contains("duplicado")));
}

#[test]
fn v1_file_without_defi_accounts_imports() {
    let mut v: Value = serde_json::from_str(PRD_EXAMPLE).unwrap();
    v.as_object_mut().unwrap().remove("defiAccounts");
    let (file, preview) = parse(&v.to_string());
    assert!(preview.valid);
    assert!(file.unwrap().defi_accounts.is_empty());
}

#[test]
fn backups_keep_last_ten() {
    let s = populated_store();
    let dir = tempfile::tempdir().unwrap();
    for _ in 0..12 {
        backup(&s, dir.path(), "1").unwrap();
    }
    let list = list_backups(dir.path()).unwrap();
    assert_eq!(list.len(), MAX_BACKUPS);
    let (file, preview) = read_file(Path::new(&list[0].path)).unwrap();
    assert!(preview.valid);
    assert_eq!(file.unwrap().wallets.len(), 2);
}

#[test]
fn pointer_conversion() {
    assert_eq!(
        pointer_to_path("/wallets/0/assets/2/transactions/5/quantity"),
        "wallets[0].assets[2].transactions[5].quantity"
    );
    assert_eq!(pointer_to_path(""), "");
}
