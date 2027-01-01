use super::*;
use chrono::TimeZone;
use rust_decimal_macros::dec;

fn quote(id: &str, usd: Decimal) -> Quote {
    Quote {
        coin_id: id.into(),
        symbol: id.to_uppercase(),
        prices: [("usd".to_string(), usd), ("brl".to_string(), usd * dec!(5))].into(),
        change_1h: None,
        change_24h: Some(dec!(1)),
        change_7d: None,
        market_cap_usd: None,
        volume_24h_usd: None,
        sparkline_7d: vec![],
        image: None,
        fetched_at: Utc::now(),
        source: "test".into(),
    }
}

fn setup() -> (Store, Wallet) {
    let s = Store::in_memory().unwrap();
    s.save_fx(&FxTable::default().with("BRL", dec!(5))).unwrap();
    s.save_quotes(&[quote("bitcoin", dec!(20000)), quote("usd-coin", dec!(1))])
        .unwrap();
    let w = create_wallet(
        &s,
        WalletInput {
            name: "Ledger".into(),
            color: "#F7931A".into(),
            icon: None,
            description: None,
        },
    )
    .unwrap();
    (s, w)
}

fn asset(s: &Store, w: &Wallet, kind: AssetKind, coin: Option<&str>, sym: &str) -> Asset {
    add_asset(
        s,
        AssetInput {
            wallet_id: w.id.clone(),
            kind,
            coin_id: coin.map(String::from),
            symbol: sym.into(),
            name: sym.into(),
            image: None,
            manual_price: None,
            manual_price_currency: None,
        },
    )
    .unwrap()
}

fn buy(s: &Store, a: &Asset, q: Decimal, p: Decimal) {
    s.upsert_transaction(&Transaction {
        id: new_id(),
        asset_id: a.id.clone(),
        tx_type: TxType::Buy,
        quantity: q,
        unit_price: Some(p),
        price_source: PriceSource::User,
        price_currency: "BRL".into(),
        fee: Decimal::ZERO,
        fee_currency: None,
        funding_source: FundingSource::Own,
        borrow_round_id: None,
        transfer_id: None,
        swap_id: None,
        origin: None,
        defi_event_id: None,
        date: Utc::now() - Duration::days(1),
        note: None,
    })
    .unwrap();
}

#[test]
fn stablecoins_and_fiat_become_cash_and_assets_are_reused() {
    let (s, w) = setup();
    let usdc = asset(&s, &w, AssetKind::Crypto, Some("usd-coin"), "USDC");
    let brl = asset(&s, &w, AssetKind::Fiat, None, "BRL");
    let btc = asset(&s, &w, AssetKind::Crypto, Some("bitcoin"), "BTC");
    let again = asset(&s, &w, AssetKind::Crypto, Some("bitcoin"), "BTC");
    assert_eq!(btc.id, again.id);
    let w = s.wallet(&w.id).unwrap();
    assert!(w.cash_asset_ids.contains(&usdc.id) && w.cash_asset_ids.contains(&brl.id));
    assert!(!w.cash_asset_ids.contains(&btc.id));
}

#[test]
fn rebalance_suggest_apply_returns_to_target() {
    let (mut s, w) = setup();
    let btc = asset(&s, &w, AssetKind::Crypto, Some("bitcoin"), "BTC");
    let brl = asset(&s, &w, AssetKind::Fiat, None, "BRL");
    // BTC at R$ 100.000 → 1 BTC = R$ 100.000; cash R$ 20.000 → 16,7%
    buy(&s, &btc, dec!(1), dec!(80000));
    buy(&s, &brl, dec!(20000), dec!(1));
    let mut wallet = s.wallet(&w.id).unwrap();
    wallet.cash_target_pct = Some(dec!(20));
    s.upsert_wallet(&wallet).unwrap();

    let v = rebalance_view(&s, &w.id).unwrap();
    let sug = v.suggestion.clone().unwrap();
    assert_eq!(sug.action, RebalanceAction::Sell);
    assert_eq!(sug.amount, dec!(4000));
    assert!(!v.dismissed);

    // Postpone hides it while out of band.
    dismiss_rebalance(&s, &w.id, RebalanceDismissal::Postpone).unwrap();
    assert!(rebalance_view(&s, &w.id).unwrap().dismissed);
    assert!(active_suggestions(&s).is_empty());

    let txs = apply_rebalance(&mut s, &w.id).unwrap();
    assert_eq!(txs.len(), 2);
    let after = rebalance_view(&s, &w.id).unwrap();
    assert_eq!(after.status.unwrap().cash_pct, dec!(20));
    assert!(after.suggestion.is_none());
    assert_eq!(position(&s, &btc.id).unwrap().quantity, dec!(0.96));
    assert_eq!(position(&s, &brl.id).unwrap().quantity, dec!(24000));
}

#[test]
fn ignore_dismissal_expires_when_amount_changes() {
    let (s, w) = setup();
    let btc = asset(&s, &w, AssetKind::Crypto, Some("bitcoin"), "BTC");
    let brl = asset(&s, &w, AssetKind::Fiat, None, "BRL");
    buy(&s, &btc, dec!(1), dec!(80000));
    buy(&s, &brl, dec!(20000), dec!(1));
    let mut wallet = s.wallet(&w.id).unwrap();
    wallet.cash_target_pct = Some(dec!(20));
    s.upsert_wallet(&wallet).unwrap();
    dismiss_rebalance(&s, &w.id, RebalanceDismissal::Ignore).unwrap();
    assert!(rebalance_view(&s, &w.id).unwrap().dismissed);
    // BTC doubles: suggestion grows a lot → shown again.
    s.save_quotes(&[quote("bitcoin", dec!(40000))]).unwrap();
    assert!(!rebalance_view(&s, &w.id).unwrap().dismissed);
}

#[test]
fn transfer_preserves_average_cost_and_links_legs() {
    let (mut s, w) = setup();
    let hold = create_wallet(
        &s,
        WalletInput {
            name: "HOLD".into(),
            color: "#000".into(),
            icon: None,
            description: None,
        },
    )
    .unwrap();
    let btc = asset(&s, &w, AssetKind::Crypto, Some("bitcoin"), "BTC");
    buy(&s, &btc, dec!(1), dec!(100000));
    buy(&s, &btc, dec!(1), dec!(200000));
    let input = TransferInput {
        from_asset_id: btc.id.clone(),
        to_wallet_id: hold.id.clone(),
        quantity: dec!(0.5),
        fee: dec!(0.0001),
        date: Utc::now(),
        note: None,
    };
    let legs = transfer(&mut s, input).unwrap();
    let dest = s.asset(&legs[1].asset_id).unwrap();
    assert_eq!(dest.wallet_id, hold.id);
    assert_eq!(position(&s, &dest.id).unwrap().avg_cost, dec!(150000));
    assert_eq!(position(&s, &btc.id).unwrap().quantity, dec!(1.4999));
    assert_eq!(position(&s, &btc.id).unwrap().avg_cost, dec!(150000));
    // Deleting one leg deletes both.
    delete_transaction(&mut s, &legs[0].id).unwrap();
    assert!(s.transactions_of(&dest.id).unwrap().is_empty());
    // Not enough balance.
    let too_much = TransferInput {
        from_asset_id: btc.id.clone(),
        to_wallet_id: hold.id,
        quantity: dec!(5),
        fee: dec!(0),
        date: Utc::now(),
        note: None,
    };
    assert!(transfer(&mut s, too_much).is_err());
}

#[test]
fn swap_sells_at_market_and_buys_destination_for_the_same_value() {
    let (mut s, w) = setup();
    let hold = create_wallet(
        &s,
        WalletInput {
            name: "HOLD".into(),
            color: "#000".into(),
            icon: None,
            description: None,
        },
    )
    .unwrap();
    let btc = asset(&s, &w, AssetKind::Crypto, Some("bitcoin"), "BTC");
    let eth = asset(&s, &hold, AssetKind::Crypto, Some("ethereum"), "ETH");
    buy(&s, &btc, dec!(1), dec!(100000));
    let input = SwapInput {
        from_asset_id: btc.id.clone(),
        to_asset_id: eth.id.clone(),
        from_quantity: dec!(0.5),
        to_quantity: dec!(20),
        unit_price: dec!(300000),
        price_currency: "brl".into(),
        date: Utc::now(),
        note: Some("  ".into()),
    };
    let legs = swap(&mut s, input.clone()).unwrap();
    assert_eq!(legs[0].tx_type, TxType::Sell);
    assert_eq!(legs[1].tx_type, TxType::Buy);
    assert!(legs
        .iter()
        .all(|l| l.origin == Some(TxOrigin::Swap) && l.note.is_none()));
    assert_eq!(legs[0].swap_id, legs[1].swap_id);
    assert_eq!(legs[1].price_currency, "BRL");
    let src = position(&s, &btc.id).unwrap();
    assert_eq!(src.quantity, dec!(0.5));
    // 0,5 × (300.000 − 100.000)
    assert_eq!(src.realized_pnl, dec!(100000));
    let dst = position(&s, &eth.id).unwrap();
    assert_eq!(dst.quantity, dec!(20));
    // R$ 150.000 given up for 20 ETH.
    assert_eq!(dst.avg_cost, dec!(7500));
    assert_eq!(dst.own_quantity, dec!(20));

    // Deleting one leg deletes both.
    delete_transaction(&mut s, &legs[1].id).unwrap();
    assert!(s.transactions_of(&eth.id).unwrap().is_empty());
    assert_eq!(position(&s, &btc.id).unwrap().quantity, dec!(1));

    let mut same = input.clone();
    same.to_asset_id = btc.id.clone();
    assert!(swap(&mut s, same).is_err());
    let mut too_much = input.clone();
    too_much.from_quantity = dec!(2);
    assert!(swap(&mut s, too_much).is_err());
    let mut no_price = input;
    no_price.unit_price = dec!(0);
    assert!(swap(&mut s, no_price).is_err());
}

#[test]
fn swap_of_a_leveraged_position_stays_leveraged() {
    let (mut s, w) = setup();
    let btc = asset(&s, &w, AssetKind::Crypto, Some("bitcoin"), "BTC");
    let usdc = asset(&s, &w, AssetKind::Crypto, Some("usd-coin"), "USDC");
    s.upsert_transaction(&Transaction {
        id: new_id(),
        asset_id: btc.id.clone(),
        tx_type: TxType::Buy,
        quantity: dec!(1),
        unit_price: Some(dec!(100000)),
        price_source: PriceSource::User,
        price_currency: "BRL".into(),
        fee: Decimal::ZERO,
        fee_currency: None,
        funding_source: FundingSource::Leverage,
        borrow_round_id: None,
        transfer_id: None,
        swap_id: None,
        origin: None,
        defi_event_id: None,
        date: Utc::now() - Duration::days(1),
        note: None,
    })
    .unwrap();
    let legs = swap(
        &mut s,
        SwapInput {
            from_asset_id: btc.id.clone(),
            to_asset_id: usdc.id.clone(),
            from_quantity: dec!(1),
            to_quantity: dec!(20000),
            unit_price: dec!(100000),
            price_currency: "BRL".into(),
            date: Utc::now(),
            note: None,
        },
    )
    .unwrap();
    assert_eq!(legs[1].funding_source, FundingSource::Leverage);
}

#[test]
fn simulate_matches_prd_use_case() {
    let (s, w) = setup();
    let btc = asset(&s, &w, AssetKind::Crypto, Some("bitcoin"), "BTC");
    buy(&s, &btc, dec!(0.15), dec!(300000));
    let sim = simulate(
        &s,
        &SimulateBuyInput {
            asset_id: Some(btc.id.clone()),
            coin_id: None,
            quantity: dec!(0.05),
            unit_price: Some(dec!(350000)),
            fee: dec!(0),
            currency: "BRL".into(),
        },
    )
    .unwrap()
    .unwrap();
    assert_eq!(sim.current_avg_cost, dec!(300000));
    assert_eq!(sim.new_avg_cost, dec!(312500));
    // Blank price → market (R$ 100.000) and estimated.
    let est = simulate(
        &s,
        &SimulateBuyInput {
            asset_id: Some(btc.id),
            coin_id: None,
            quantity: dec!(0.05),
            unit_price: None,
            fee: dec!(0),
            currency: "BRL".into(),
        },
    )
    .unwrap()
    .unwrap();
    assert!(est.estimated);
    assert_eq!(est.unit_price, dec!(100000));
}

fn aave_account(s: &Store) -> DefiAccount {
    let acc = DefiAccount {
        id: "acc".into(),
        protocol: "aave-v3".into(),
        address: "0x5e7a0c1d9b3f24e86a1c0d4b7f92e3a8c6b1d0f4".into(),
        ens: None,
        label: "Aave".into(),
        chains: vec!["ethereum".into()],
        display_units: vec!["BTC".into(), "USD".into()],
        last_synced_block: Default::default(),
        last_synced_at: None,
        history_start: None,
        target_leverage: None,
        reserve_usd: None,
    };
    s.upsert_defi_account(&acc).unwrap();
    acc
}

fn ev(t: DefiEventType, asset: &str, amount: Decimal, usd: Decimal, day: u32) -> DefiEvent {
    DefiEvent {
        id: new_id(),
        account_id: "acc".into(),
        chain: "ethereum".into(),
        market: "0xpool".into(),
        tx_hash: format!("0x{day}{t:?}"),
        log_index: 0,
        event_type: t,
        asset: asset.into(),
        asset_address: None,
        amount,
        value_usd_at_date: Some(usd),
        debt_asset: None,
        debt_amount: None,
        is_debt: false,
        date: Utc.with_ymd_and_hms(2026, 1, day, 0, 0, 0).unwrap(),
        classification: Classification::default_for(t),
        reviewed: false,
        reason: None,
        note: None,
        borrow_round_id: None,
        destination_wallet_id: None,
        source_wallet_id: None,
        source_amount: None,
        ignored: false,
    }
}

fn snapshot(btc_usd: Decimal, collateral_btc: Decimal) -> DefiSnapshot {
    let pos = |asset: &str, amount: Decimal, price: Decimal| ReservePosition {
        chain: "ethereum".into(),
        market: "0xpool".into(),
        market_name: "AaveV3Ethereum".into(),
        asset: asset.into(),
        asset_address: "0x".into(),
        asset_name: asset.into(),
        image: None,
        amount,
        usd: amount * price,
        usd_per_token: price,
        apy: dec!(0.01),
        is_collateral: true,
    };
    DefiSnapshot {
        account_id: "acc".into(),
        supplies: vec![pos("WBTC", collateral_btc, btc_usd)],
        borrows: vec![pos("USDC", dec!(6300), dec!(1))],
        markets: vec![MarketState {
            chain: "ethereum".into(),
            market: "0xpool".into(),
            market_name: "AaveV3Ethereum".into(),
            health_factor: Some(dec!(1.4)),
            total_collateral_usd: collateral_btc * btc_usd,
            total_debt_usd: dec!(6300),
            net_worth_usd: collateral_btc * btc_usd - dec!(6300),
            ltv: dec!(0.73),
            liquidation_threshold: dec!(0.78),
            net_apy: dec!(0),
        }],
        blocks: Default::default(),
        fetched_at: Utc::now(),
        source: "api".into(),
    }
}

#[test]
fn aave_flow_classify_new_deposits_and_hold_entries() {
    let (mut s, _w) = setup();
    let hold = create_wallet(
        &s,
        WalletInput {
            name: "HOLD".into(),
            color: "#000".into(),
            icon: None,
            description: None,
        },
    )
    .unwrap();
    aave_account(&s);
    let supply = ev(DefiEventType::Supply, "WBTC", dec!(0.3), dec!(18000), 1);
    let borrow = ev(DefiEventType::Borrow, "USDC", dec!(6000), dec!(6000), 2);
    let supply2 = ev(DefiEventType::Supply, "WBTC", dec!(0.1), dec!(6000), 3);
    let w1 = ev(DefiEventType::Withdraw, "WBTC", dec!(0.2), dec!(30000), 10);
    let w2 = ev(DefiEventType::Withdraw, "WBTC", dec!(0.13), dec!(19500), 11);
    s.merge_synced_events(&[
        supply.clone(),
        borrow.clone(),
        supply2,
        w1.clone(),
        w2.clone(),
    ])
    .unwrap();
    s.save_defi_snapshot(&snapshot(dec!(150000), dec!(0.07)))
        .unwrap();
    assert_eq!(new_deposits(&s).unwrap().len(), 3);

    // Expense requires a reason; supplies can't be expense.
    let bad = ClassifyInput {
        event_id: borrow.id.clone(),
        classification: Classification::Expense,
        reason: None,
        note: None,
        destination_wallet_id: None,
        source_wallet_id: None,
        source_amount: None,
    };
    assert!(classify_event(&mut s, bad).is_err());
    let bad2 = ClassifyInput {
        event_id: supply.id.clone(),
        classification: Classification::Expense,
        reason: Some("x".into()),
        note: None,
        destination_wallet_id: None,
        source_wallet_id: None,
        source_amount: None,
    };
    assert!(classify_event(&mut s, bad2).is_err());

    for (id, dest) in [(&w1.id, &hold.id), (&w2.id, &hold.id)] {
        classify_event(
            &mut s,
            ClassifyInput {
                event_id: id.clone(),
                classification: Classification::Withdrawal,
                reason: None,
                note: None,
                destination_wallet_id: Some(dest.clone()),
                source_wallet_id: None,
                source_amount: None,
            },
        )
        .unwrap();
    }
    // Before marking own capital: whole withdrawals land as recovered capital.
    let hold_txs = |s: &Store| -> Vec<Transaction> {
        s.transactions()
            .unwrap()
            .into_iter()
            .filter(|t| t.defi_event_id.is_some())
            .collect()
    };
    assert_eq!(hold_txs(&s).len(), 2);

    classify_event(
        &mut s,
        ClassifyInput {
            event_id: supply.id.clone(),
            classification: Classification::OwnCapital,
            reason: None,
            note: None,
            destination_wallet_id: None,
            source_wallet_id: None,
            source_amount: None,
        },
    )
    .unwrap();
    // Immediate recalculation: 0.3 own → w1 0.2 recovered; w2 0.1 recovered + 0.03 profit.
    let txs = hold_txs(&s);
    assert_eq!(txs.len(), 3);
    let profit: Decimal = txs
        .iter()
        .filter(|t| t.origin == Some(TxOrigin::RealizedProfit))
        .map(|t| t.quantity)
        .sum();
    let recovered: Decimal = txs
        .iter()
        .filter(|t| t.origin == Some(TxOrigin::CapitalRecovered))
        .map(|t| t.quantity)
        .sum();
    assert_eq!(profit, dec!(0.03));
    assert_eq!(recovered, dec!(0.3));
    assert!(txs
        .iter()
        .all(|t| t.unit_price == Some(dec!(150000)) && t.price_currency == "USD"));
    assert_eq!(new_deposits(&s).unwrap().len(), 2);

    let view = defi_position(&s, "acc").unwrap();
    let btc = view.report.units.iter().find(|u| u.unit == "BTC").unwrap();
    assert_eq!(btc.capital_at_risk, dec!(0));
    assert_eq!(btc.realized_profit, dec!(0.03));
    assert!(view.health_factor_alert);
    assert_eq!(view.min_health_factor, Some(dec!(1.4)));

    // HOLD wallet now holds 0.33 BTC.
    let hold_view = portfolio_view(&s, Some(&hold.id)).unwrap();
    assert_eq!(hold_view.rows[0].quantity, dec!(0.33));

    let proj = project_withdraw(
        &s,
        &ProjectWithdrawInput {
            account_id: "acc".into(),
            chain: "ethereum".into(),
            asset: "WBTC".into(),
            amount: dec!(0.01),
        },
    )
    .unwrap();
    assert!(proj.projected.unwrap() < dec!(1.4));
}

#[test]
fn consolidated_view_includes_aave_rows_with_negative_debt() {
    let (s, _) = setup();
    aave_account(&s);
    s.save_defi_snapshot(&snapshot(dec!(20000), dec!(1)))
        .unwrap();
    let v = portfolio_view(&s, None).unwrap();
    let debt = v.rows.iter().find(|r| r.is_debt).unwrap();
    assert_eq!(debt.value, Some(dec!(-31500)));
    assert!(v.rows.iter().any(|r| r.source == "aave" && !r.is_debt));
    assert_eq!(v.summary.total, dec!(100000) - dec!(31500));
}

#[test]
fn compact_money_formats() {
    assert_eq!(compact_money(dec!(1234567), "BRL", "pt-BR"), "R$ 1,23 mi");
    assert_eq!(compact_money(dec!(1234567), "USD", "en"), "$1.23M");
    assert_eq!(compact_money(dec!(950), "BRL", "pt-BR"), "R$ 950,00");
}

/// C1.33: synthetic base with 500 positions and 10k transactions.
#[test]
fn performance_500_positions_10k_transactions() {
    let s = Store::in_memory().unwrap();
    s.save_fx(&FxTable::default().with("BRL", dec!(5))).unwrap();
    let mut quotes = vec![];
    let mut wallets = vec![];
    for i in 0..5 {
        wallets.push(
            create_wallet(
                &s,
                WalletInput {
                    name: format!("W{i}"),
                    color: "#000".into(),
                    icon: None,
                    description: None,
                },
            )
            .unwrap(),
        );
    }
    let mut assets = vec![];
    for i in 0..500 {
        let coin = format!("coin-{i}");
        quotes.push(quote(&coin, Decimal::from(i + 1)));
        assets.push(asset(
            &s,
            &wallets[i % 5],
            AssetKind::Crypto,
            Some(&coin),
            &format!("C{i}"),
        ));
    }
    s.save_quotes(&quotes).unwrap();
    let mut st = s;
    st.atomic(|s| {
        for n in 0..10_000 {
            let a = &assets[n % 500];
            s.upsert_transaction(&Transaction {
                id: new_id(),
                asset_id: a.id.clone(),
                tx_type: if n % 7 == 6 {
                    TxType::Sell
                } else {
                    TxType::Buy
                },
                quantity: dec!(0.1),
                unit_price: Some(Decimal::from(n % 100 + 1)),
                price_source: PriceSource::User,
                price_currency: "BRL".into(),
                fee: dec!(0.01),
                fee_currency: Some("BRL".into()),
                funding_source: FundingSource::Own,
                borrow_round_id: None,
                transfer_id: None,
                swap_id: None,
                origin: None,
                defi_event_id: None,
                date: Utc::now() - Duration::minutes(10_000 - n as i64),
                note: None,
            })?;
        }
        Ok(())
    })
    .unwrap();
    let t = std::time::Instant::now();
    let v = portfolio_view(&st, None).unwrap();
    let elapsed = t.elapsed();
    println!("view with 500 positions / 10k txs: {elapsed:?}");
    assert_eq!(v.rows.len(), 500);
    assert!(elapsed.as_millis() < 1500, "{elapsed:?}");
}

#[test]
fn refresh_list_includes_stablecoins() {
    let (s, w) = setup();
    asset(&s, &w, AssetKind::Crypto, Some("bitcoin"), "BTC");
    asset(&s, &w, AssetKind::Crypto, Some("usd-coin"), "USDC");
    asset(&s, &w, AssetKind::Crypto, Some("tether"), "USDT");
    asset(&s, &w, AssetKind::Crypto, Some("brz"), "BRZ");
    let settings = Settings {
        display_units: vec![],
        ..Settings::default()
    };
    let ids: Vec<String> = coins_to_refresh(&s, &settings)
        .into_iter()
        .map(|c| c.coin_id)
        .collect();
    // Their quote shows a depeg; they go in the same batched request as the others.
    let mut ids = ids;
    ids.sort();
    assert_eq!(ids, vec!["bitcoin", "brz", "tether", "usd-coin"]);
}

#[test]
fn own_capital_supply_takes_the_amount_out_of_the_source_wallet() {
    let (mut s, ledger) = setup();
    let btc = asset(&s, &ledger, AssetKind::Crypto, Some("bitcoin"), "BTC");
    buy(&s, &btc, dec!(0.5), dec!(250000));
    let empty = create_wallet(
        &s,
        WalletInput {
            name: "Vazia".into(),
            color: "#000".into(),
            icon: None,
            description: None,
        },
    )
    .unwrap();
    aave_account(&s);
    let mut supply = ev(DefiEventType::Supply, "WBTC", dec!(0.3), dec!(6000), 1);
    supply.date = Utc::now() - Duration::hours(1);
    let mut big = ev(DefiEventType::Supply, "WBTC", dec!(0.6), dec!(12000), 2);
    big.date = Utc::now() - Duration::hours(1);
    s.merge_synced_events(&[supply.clone(), big.clone()])
        .unwrap();

    let mark = |s: &mut Store, id: &str, c: Classification, src: Option<&str>| {
        classify_event(
            s,
            ClassifyInput {
                event_id: id.into(),
                classification: c,
                reason: None,
                note: None,
                destination_wallet_id: None,
                source_wallet_id: src.map(String::from),
                source_amount: None,
            },
        )
    };
    let qty = |s: &Store| {
        let txs = s.transactions_of(&btc.id).unwrap();
        compute_position(&txs, "BTC", "BRL", &s.fx().unwrap())
    };

    // Not enough in the wallet, or no such coin there: refused, nothing recorded.
    let err = mark(
        &mut s,
        &big.id,
        Classification::OwnCapital,
        Some(&ledger.id),
    )
    .unwrap_err();
    assert_eq!(err.code, "defi.source_insufficient");
    let err = mark(
        &mut s,
        &supply.id,
        Classification::OwnCapital,
        Some(&empty.id),
    )
    .unwrap_err();
    assert_eq!(err.code, "defi.source_asset_missing");
    assert_eq!(qty(&s).quantity, dec!(0.5));

    // Marked with the source: 0.3 leaves the wallet at average cost, no gain or loss.
    let e = mark(
        &mut s,
        &supply.id,
        Classification::OwnCapital,
        Some(&ledger.id),
    )
    .unwrap();
    assert_eq!(e.source_wallet_id.as_deref(), Some(ledger.id.as_str()));
    let p = qty(&s);
    assert_eq!(p.quantity, dec!(0.2));
    assert_eq!(p.avg_cost, dec!(250000));
    assert_eq!(p.realized_pnl, dec!(0));
    let out: Vec<Transaction> = s
        .transactions_of(&btc.id)
        .unwrap()
        .into_iter()
        .filter(|t| t.origin == Some(TxOrigin::AaveSupply))
        .collect();
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].tx_type, TxType::TransferOut);
    assert_eq!(out[0].defi_event_id.as_deref(), Some(supply.id.as_str()));

    // Re-marking (e.g. a resync) doesn't take it out twice.
    mark(
        &mut s,
        &supply.id,
        Classification::OwnCapital,
        Some(&ledger.id),
    )
    .unwrap();
    sync_hold_entries(&mut s, "acc").unwrap();
    assert_eq!(qty(&s).quantity, dec!(0.2));

    // Back to leverage: the outflow is undone and the source forgotten.
    let e = mark(
        &mut s,
        &supply.id,
        Classification::Leverage,
        Some(&ledger.id),
    )
    .unwrap();
    assert_eq!(e.source_wallet_id, None);
    assert_eq!(qty(&s).quantity, dec!(0.5));

    // Own capital from outside the app: nothing leaves any wallet.
    mark(&mut s, &supply.id, Classification::OwnCapital, None).unwrap();
    assert_eq!(qty(&s).quantity, dec!(0.5));
}

#[test]
fn own_capital_supply_takes_the_fee_out_of_the_source_wallet_too() {
    let (mut s, ledger) = setup();
    let btc = asset(&s, &ledger, AssetKind::Crypto, Some("bitcoin"), "BTC");
    buy(&s, &btc, dec!(0.5), dec!(250000));
    aave_account(&s);
    let mut supply = ev(DefiEventType::Supply, "WBTC", dec!(0.3), dec!(6000), 1);
    supply.date = Utc::now() - Duration::hours(1);
    s.merge_synced_events(std::slice::from_ref(&supply))
        .unwrap();

    let mark = |s: &mut Store, c: Classification, amount: Option<rust_decimal::Decimal>| {
        classify_event(
            s,
            ClassifyInput {
                event_id: supply.id.clone(),
                classification: c,
                reason: None,
                note: None,
                destination_wallet_id: None,
                source_wallet_id: Some(ledger.id.clone()),
                source_amount: amount,
            },
        )
    };
    let qty = |s: &Store| {
        let txs = s.transactions_of(&btc.id).unwrap();
        compute_position(&txs, "BTC", "BRL", &s.fx().unwrap()).quantity
    };

    // Less than the supply can't have left the wallet; more than it holds neither.
    let err = mark(&mut s, Classification::OwnCapital, Some(dec!(0.29))).unwrap_err();
    assert_eq!(err.code, "defi.source_amount_below");
    let err = mark(&mut s, Classification::OwnCapital, Some(dec!(0.51))).unwrap_err();
    assert_eq!(err.code, "defi.source_insufficient");

    // 0.31 left the wallet for a 0.3 supply: 0.01 was the fee.
    let e = mark(&mut s, Classification::OwnCapital, Some(dec!(0.31))).unwrap();
    assert_eq!(e.source_amount, Some(dec!(0.31)));
    assert_eq!(qty(&s), dec!(0.19));
    let out = s
        .transactions_of(&btc.id)
        .unwrap()
        .into_iter()
        .find(|t| t.origin == Some(TxOrigin::AaveSupply))
        .unwrap();
    assert_eq!((out.quantity, out.fee), (dec!(0.3), dec!(0.01)));
    assert_eq!(out.fee_currency.as_deref(), Some("BTC"));

    // A resync keeps it, and writes (so sends) nothing; back to leverage forgets it.
    s.enable_sync().unwrap();
    let queued = s.outbox_len().unwrap();
    sync_hold_entries(&mut s, "acc").unwrap();
    assert_eq!(s.outbox_len().unwrap(), queued);
    assert_eq!(qty(&s), dec!(0.19));
    let e = mark(&mut s, Classification::Leverage, Some(dec!(0.31))).unwrap();
    assert_eq!(e.source_amount, None);
    assert_eq!(qty(&s), dec!(0.5));
}

#[test]
fn multichain_accounts_split_into_one_account_per_network() {
    let (mut s, _w) = setup();
    let mut acc = aave_account(&s);
    acc.chains = vec!["arbitrum".into(), "ethereum".into()];
    acc.last_synced_block = [
        ("arbitrum".to_string(), 10u64),
        ("ethereum".to_string(), 20u64),
    ]
    .into_iter()
    .collect();
    s.upsert_defi_account(&acc).unwrap();
    let mut arb = ev(DefiEventType::Supply, "WBTC", dec!(0.2), dec!(12000), 1);
    arb.chain = "arbitrum".into();
    let eth = ev(DefiEventType::Supply, "WBTC", dec!(0.3), dec!(18000), 2);
    let borrow = ev(DefiEventType::Borrow, "USDC", dec!(6000), dec!(6000), 3);
    s.merge_synced_events(&[arb.clone(), eth.clone(), borrow.clone()])
        .unwrap();
    classify_event(
        &mut s,
        ClassifyInput {
            event_id: borrow.id.clone(),
            classification: Classification::Leverage,
            reason: None,
            note: None,
            destination_wallet_id: None,
            source_wallet_id: None,
            source_amount: None,
        },
    )
    .unwrap();
    let mut snap = snapshot(dec!(60000), dec!(0.3));
    let mut arb_pos = snap.supplies[0].clone();
    arb_pos.chain = "arbitrum".into();
    snap.supplies.push(arb_pos);
    s.save_defi_snapshot(&snap).unwrap();

    assert_eq!(split_multichain_accounts(&mut s).unwrap(), 1);
    // Idempotent: nothing left to split.
    assert_eq!(split_multichain_accounts(&mut s).unwrap(), 0);

    let accounts = s.defi_accounts().unwrap();
    assert_eq!(accounts.len(), 2);
    let kept = accounts.iter().find(|a| a.id == "acc").unwrap();
    let other = accounts.iter().find(|a| a.id != "acc").unwrap();
    assert_eq!(kept.chains, vec!["arbitrum".to_string()]);
    assert_eq!(kept.label, "Aave · Arbitrum");
    assert_eq!(kept.last_synced_block.get("arbitrum"), Some(&10));
    assert_eq!(other.chains, vec!["ethereum".to_string()]);
    assert_eq!(other.label, "Aave · Ethereum");
    assert_eq!(other.address, kept.address);
    assert_eq!(other.last_synced_block.get("ethereum"), Some(&20));

    let ids = |id: &str| -> Vec<String> {
        s.defi_events(id)
            .unwrap()
            .into_iter()
            .map(|e| e.id)
            .collect()
    };
    assert_eq!(ids("acc"), vec![arb.id.clone()]);
    assert_eq!(ids(&other.id), vec![eth.id.clone(), borrow.id.clone()]);
    assert_eq!(s.defi_event(&eth.id).unwrap().account_id, other.id);
    assert_eq!(s.borrow_rounds(&other.id).unwrap().len(), 1);
    assert!(s.borrow_rounds("acc").unwrap().is_empty());

    let kept_snap = s.defi_snapshot("acc").unwrap().unwrap();
    assert!(kept_snap.supplies.iter().all(|p| p.chain == "arbitrum"));
    assert!(kept_snap.markets.is_empty());
    let other_snap = s.defi_snapshot(&other.id).unwrap().unwrap();
    assert_eq!(other_snap.supplies.len(), 1);
    assert_eq!(other_snap.markets.len(), 1);
}

#[test]
fn imported_coins_get_logo_and_name_from_the_catalog() {
    let (mut s, w) = setup();
    s.replace_catalog(&[portfolio_core::quote::CatalogCoin {
        id: "bitcoin".into(),
        symbol: "BTC".into(),
        name: "Bitcoin".into(),
        image: Some("https://img/btc.png".into()),
        rank: Some(1),
    }])
    .unwrap();
    let btc = asset(&s, &w, AssetKind::Crypto, Some("bitcoin"), "BTC");
    let mut named = asset(&s, &w, AssetKind::Manual, None, "XYZ");
    named.name = "Minha moeda".into();
    s.upsert_asset(&named).unwrap();

    assert_eq!(complete_assets_from_catalog(&s).unwrap(), 1);
    let btc = s.asset(&btc.id).unwrap();
    assert_eq!(btc.name, "Bitcoin");
    assert_eq!(btc.image.as_deref(), Some("https://img/btc.png"));
    assert_eq!(s.asset(&named.id).unwrap().name, "Minha moeda");
    // Nothing left to complete.
    assert_eq!(complete_assets_from_catalog(&s).unwrap(), 0);
}

#[test]
fn history_since_respects_cutoff() {
    let s = Store::in_memory().unwrap();
    let mut acc = aave_account(&s);
    let day = |d: u32| Utc.with_ymd_and_hms(2026, 12, d, 12, 0, 0).unwrap();
    assert_eq!(history_since(&acc), None, "first sync reads everything");

    acc.history_start = Some(day(10));
    assert_eq!(
        history_since(&acc),
        Some(day(10)),
        "first sync starts at the cutoff"
    );

    acc.last_synced_at = Some(day(10));
    assert_eq!(
        history_since(&acc),
        Some(day(10)),
        "the one-day overlap never crosses the cutoff"
    );

    acc.last_synced_at = Some(day(14));
    assert_eq!(history_since(&acc), Some(day(13)));

    acc.history_start = None;
    assert_eq!(history_since(&acc), Some(day(13)));
}

#[test]
fn aave_events_are_listed_latest_first() {
    let mut s = Store::in_memory().unwrap();
    aave_account(&s);
    let first = ev(DefiEventType::Supply, "WBTC", dec!(1), dec!(30000), 1);
    let second = ev(DefiEventType::Borrow, "USDC", dec!(500), dec!(500), 2);
    let third = ev(DefiEventType::Supply, "WBTC", dec!(0.5), dec!(20000), 3);
    s.merge_synced_events(&[second.clone(), third.clone(), first.clone()])
        .unwrap();
    let expected = vec![third.id, second.id, first.id];
    let ids = |evs: Vec<DefiEvent>| evs.into_iter().map(|e| e.id).collect::<Vec<_>>();

    assert_eq!(ids(defi_position(&s, "acc").unwrap().events), expected);
    assert_eq!(ids(new_deposits(&s).unwrap()), expected);
}

#[test]
fn ignored_events_leave_the_history() {
    let mut s = Store::in_memory().unwrap();
    aave_account(&s);
    let old_supply = ev(DefiEventType::Supply, "WBTC", dec!(1), dec!(30000), 1);
    let old_withdraw = ev(DefiEventType::Withdraw, "WBTC", dec!(1), dec!(40000), 2);
    let supply = ev(DefiEventType::Supply, "WBTC", dec!(0.07), dec!(6000), 3);
    s.merge_synced_events(&[old_supply.clone(), old_withdraw.clone(), supply.clone()])
        .unwrap();
    s.save_defi_snapshot(&snapshot(dec!(150000), dec!(0.07)))
        .unwrap();
    assert_eq!(new_deposits(&s).unwrap().len(), 2);

    let ids = vec![old_supply.id.clone(), old_withdraw.id.clone()];
    assert_eq!(set_events_ignored(&mut s, &ids, true).unwrap(), 2);
    assert_eq!(
        set_events_ignored(&mut s, &ids, true).unwrap(),
        0,
        "idempotent"
    );

    let pending = new_deposits(&s).unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].id, supply.id);

    // Still stored (a sync doesn't bring it back as new) but out of the reconciliation.
    let view = defi_position(&s, "acc").unwrap();
    assert_eq!(view.events.len(), 3);
    let wbtc = view
        .reconciliation
        .iter()
        .find(|l| l.asset == "WBTC" && !l.is_debt)
        .unwrap();
    assert_eq!(wbtc.computed, dec!(0.07), "only the kept supply counts");
    assert!(wbtc.difference.is_zero());
    assert_eq!(
        s.merge_synced_events(std::slice::from_ref(&old_supply))
            .unwrap(),
        0
    );
    assert!(s.defi_event(&old_supply.id).unwrap().ignored);

    // Restoring brings them back.
    assert_eq!(set_events_ignored(&mut s, &ids, false).unwrap(), 2);
    assert_eq!(new_deposits(&s).unwrap().len(), 2);
}

#[test]
fn leverage_plan_is_saved_and_validated() {
    let s = Store::in_memory().unwrap();
    let acc = aave_account(&s);
    let plan = |l: Option<Decimal>, r: Option<Decimal>| DefiLeveragePlanInput {
        account_id: acc.id.clone(),
        target_leverage: l,
        reserve_usd: r,
    };
    let saved = set_defi_leverage_plan(&s, plan(Some(dec!(2.50)), Some(dec!(15000.00)))).unwrap();
    assert_eq!(saved.target_leverage, Some(dec!(2.5)));
    assert_eq!(saved.reserve_usd, Some(dec!(15000)));
    assert_eq!(
        s.defi_account(&acc.id).unwrap().reserve_usd,
        Some(dec!(15000))
    );

    for (l, r, code) in [
        (Some(dec!(1)), None, "defi.target_leverage_range"),
        (Some(dec!(21)), None, "defi.target_leverage_range"),
        (None, Some(dec!(-1)), "defi.reserve_negative"),
    ] {
        let err = set_defi_leverage_plan(&s, plan(l, r)).unwrap_err();
        assert_eq!(err.code, code);
    }

    // A zero reserve clears it; None clears the target.
    let cleared = set_defi_leverage_plan(&s, plan(None, Some(Decimal::ZERO))).unwrap();
    assert_eq!((cleared.target_leverage, cleared.reserve_usd), (None, None));
}

#[test]
fn only_valid_drawings_are_saved() {
    let (s, _) = setup();
    let ok = ChartDrawing {
        id: "d1".into(),
        coin_id: "bitcoin".into(),
        tool: DrawingTool::Text,
        points: vec![DrawingPoint {
            t: Utc::now(),
            price: 100.0,
        }],
        color: "#3861fb".into(),
        text: Some("suporte".into()),
        style: Default::default(),
    };
    save_drawing(&s, &ok).unwrap();
    let bad = |f: fn(&mut ChartDrawing)| {
        let mut d = ok.clone();
        f(&mut d);
        assert!(save_drawing(&s, &d).is_err());
    };
    bad(|d| d.points.clear());
    bad(|d| d.points[0].price = f64::NAN);
    bad(|d| d.color = "red".into());
    bad(|d| d.text = Some("x".repeat(201)));
    bad(|d| d.style.width = f64::NAN);
    bad(|d| d.style.fill = Some(101));
    bad(|d| d.style.text_size = 0);
    bad(|d| d.style.hidden_levels = vec![f64::INFINITY]);
    assert_eq!(s.drawings("bitcoin").unwrap(), vec![ok]);
}
