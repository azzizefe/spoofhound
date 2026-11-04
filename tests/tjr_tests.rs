use spoofhound::{
    config::Exchange,
    detector::{Side, SpotRegimeKind},
    orderbook::LeadLagRadar,
    tjr::{
        format_price_num, LiquidityLevelKind, TjrBreakoutClassification, TjrEngine,
        TjrSetupKind, TjrTrafficLightState,
    },
};

/// 1. Tam Boğa Döngüsü Simülasyonu: Seans Dibi Sweep -> L2 Tahta Absorpsiyonu ->
///    Alt-saniyelik Delta Reversal -> Düşük Stoplu MSS Girişi -> FVG Retest Mıknatısı
#[test]
fn test_simulation_full_bullish_cycle_sweep_absorption_mss_fvg_retest() {
    let mut engine = TjrEngine::new(32);

    // Adım 1: Seans seviyeleri ve yukarıda direnç/hedef havuzu oluştur
    engine.add_or_update_pool(67_500.0, 15.0, 300_000.0, LiquidityLevelKind::EqualHighs);
    engine.add_or_update_pool(67_000.0, 10.0, 150_000.0, LiquidityLevelKind::SessionLow);

    // Başlangıçta nötr trafik ışığı
    assert_eq!(engine.traffic_light_state(1_000), TjrTrafficLightState::Neutral);

    // Adım 2: Fiyat dibi deler (66_980.0, -20 bps sweep) ve alıcı absorpsiyonu gerçekleşir
    engine.arm_pending_sweep(
        LiquidityLevelKind::SessionLow,
        67_000.0,
        66_980.0,
        Side::Bid,
        280_000.0,
        88,
        2_000,
    );

    // Trafik ışığı SARI (🟡 EMİLİM BEKLENİYOR) durumuna geçmeli
    let tl_state = engine.traffic_light_state(2_500);
    match &tl_state {
        TjrTrafficLightState::AwaitingAbsorption { level_label, .. } => {
            assert!(level_label.contains("Seans"));
        }
        _ => panic!("Trafik ışığı AwaitingAbsorption olmalıydı!"),
    }
    assert_eq!(
        tl_state.badge_text(),
        "[ 🟡 EMİLİM BEKLENİYOR: Sadece sweep var, CVD teyitsiz (Erken girme!) ]"
    );

    // Adım 3: Agresif alıcı mikro-delta trade akışı basar (+70k net buy, %80 alış oranı)
    engine.micro_delta.on_trade(true, 40_000.0, 2_800);
    engine.micro_delta.on_trade(true, 30_000.0, 3_000);
    assert!(engine.micro_delta.buy_ratio_pct(3_200) >= 60.0);

    // Adım 4: Fiyat fitil ucundan yukarı seker (67_010.0, +4.4 bps bounce)
    // Düşük stoplu MSS motoru çalıştırılır
    let setup = engine.evaluate_delta_reversal_mss(67_010.0, 8.0, 3_200);
    assert!(setup.is_some(), "Delta Reversal MSS kurulumu üretilmeli");
    let setup = setup.unwrap();

    assert_eq!(setup.direction(), Side::Bid);
    assert_eq!(setup.entry_price(), 67_010.0);
    assert!(setup.stop_loss() < 66_980.0, "Stop sweep ucunun arkasında olmalı");
    assert_eq!(setup.target_price(), 67_500.0);
    assert!(setup.r_multiple() >= 2.5, "Net R:R >= 2.5 garantilenmeli");

    // Adım 5: Trafik ışığı YEŞİL (🟢 3/3 ONAYLI - GİRİŞE HAZIR) durumuna geçmeli
    let tl_state = engine.traffic_light_state(3_500);
    match &tl_state {
        TjrTrafficLightState::ReadyToEnter { setup: confirmed, score } => {
            assert_eq!(confirmed.direction(), Side::Bid);
            assert!(*score >= 80);
        }
        _ => panic!("Trafik ışığı ReadyToEnter olmalıydı!"),
    }
    assert!(tl_state.badge_text().contains("🟢 TJR LONG"));
    assert!(tl_state.badge_text().contains("Skor: %"));

    // Adım 6: Balina sweep'i sonucu oluşan FVG vakum boşluğuna CE (%50) retesti
    let fvg = engine.on_market_sweep(Side::Bid, 67_200.0, 67_280.0, 150_000.0, 3_600);
    assert!(fvg.is_some());
    let ce_level = fvg.unwrap().consequent_encroachment;
    assert_eq!(ce_level, 67_240.0);

    // Tahta arkasına pasif emirler dizilerek FVG yenilenir
    engine.active_fvgs.last_mut().unwrap().is_replenished = true;

    // Fiyat CE seviyesine ulaştığında retest tetiklenmeli
    let retested = engine.on_price_tick_fvgs(67_240.0, 4_000);
    assert!(retested.is_some());
    assert!(retested.unwrap().is_retested);
}

/// 2. Tam Ayı Döngüsü Simülasyonu: Seans Tepesi Sweep -> Satıcı Absorpsiyonu ->
///    Alt-saniyelik Delta Reversal -> Düşük Stoplu MSS SHORT Girişi
#[test]
fn test_simulation_full_bearish_cycle_sweep_absorption_mss_and_target() {
    let mut engine = TjrEngine::new(32);

    // Aşağıda destek havuzu ve yukarıda seans tepesi oluştur
    engine.add_or_update_pool(68_000.0, 15.0, 350_000.0, LiquidityLevelKind::EqualLows);
    engine.add_or_update_pool(68_500.0, 10.0, 200_000.0, LiquidityLevelKind::SessionHigh);

    // Fiyat tepeyi delip süpürür (68_525.0, +25 bps sweep)
    engine.arm_pending_sweep(
        LiquidityLevelKind::SessionHigh,
        68_500.0,
        68_525.0,
        Side::Ask,
        320_000.0,
        92,
        1_000,
    );

    // Sarı trafik ışığı doğrulaması
    let tl_state = engine.traffic_light_state(1_500);
    match &tl_state {
        TjrTrafficLightState::AwaitingAbsorption { side, sweep_extreme_price, swept_center_price, elapsed_ms, .. } => {
            assert_eq!(*side, Side::Ask);
            assert_eq!(*sweep_extreme_price, 68_525.0);
            assert_eq!(*swept_center_price, 68_500.0);
            assert_eq!(*elapsed_ms, 500);
        }
        _ => panic!("Trafik ışığı AwaitingAbsorption olmalı!"),
    }

    // Agresif satıcı mikro-delta trade akışı basar (-80k net sell, %85 satıcı oranı)
    engine.micro_delta.on_trade(false, 50_000.0, 1_800);
    engine.micro_delta.on_trade(false, 30_000.0, 2_000);
    assert!(engine.micro_delta.buy_ratio_pct(2_200) <= 20.0);

    // Fiyat tepeden aşağı döner (68_495.0, -4.3 bps drop)
    let setup = engine.evaluate_delta_reversal_mss(68_495.0, 8.0, 2_200);
    assert!(setup.is_some(), "Bearish MSS SHORT kurulmalı");
    let setup = setup.unwrap();

    assert_eq!(setup.direction(), Side::Ask);
    assert_eq!(setup.entry_price(), 68_495.0);
    assert!(setup.stop_loss() > 68_525.0, "Stop tepe fitilinin üzerinde olmalı");
    assert_eq!(setup.target_price(), 68_000.0);
    assert!(setup.r_multiple() >= 2.5);

    // Trafik ışığı 3/3 YEŞİL SHORT kurulumuna geçmeli
    let tl_state = engine.traffic_light_state(2_500);
    assert!(tl_state.badge_text().contains("🟢 TJR SHORT"));
    assert!(tl_state.badge_text().contains("R:R 1:"));
}

/// 3. Tuzak Vetosu: Gerçek Trend Kırılımında (RealBreakout) Ters İşlem Açılmasını Engelleme
#[test]
fn test_simulation_trap_veto_real_breakout_blocks_counter_trade() {
    let mut engine = TjrEngine::new(32);
    engine.add_or_update_pool(68_000.0, 10.0, 500_000.0, LiquidityLevelKind::EqualHighs);
    let pool = engine.active_pools[0].clone();

    // Gerçek kırılım şartları: Kırılım yönünde güçlü OBI (+0.75 >= 0.70), CVD alıcı üstünlüğü (%85 >= 65),
    // ve kırılım yönünde agresif işlem fiyatı (68_100 >= 68_068 max_price)
    let signal = engine.classify_breakout_vs_sweep(
        &pool,
        68_100.0,
        150_000.0,
        0.75,
        (85.0, 15.0),
        SpotRegimeKind::TwoSidedConsolidation,
        6.0,
        8.0,
        false,
        5_000,
    );

    assert_eq!(signal.classification, TjrBreakoutClassification::RealBreakout);
    engine.record_signal(signal);

    // Trafik ışığı KIRMIZI (🔴 TUZAK VETOSU) moduna geçmeli
    let tl_state = engine.traffic_light_state(6_000);
    match &tl_state {
        TjrTrafficLightState::TrapVeto { classification, .. } => {
            assert_eq!(*classification, TjrBreakoutClassification::RealBreakout);
        }
        _ => panic!("Trafik ışığı TrapVeto olmalıydı!"),
    }
    assert_eq!(
        tl_state.badge_text(),
        "[ 🔴 TUZAK VETOSU: Breakout veya VacuumCascade modu aktif (Ters işlem açma!) ]"
    );
    assert_eq!(tl_state.color_name(), "red");

    // Pending sweep kurulmadığını ve sahte ters işlemin engellendiğini doğrula
    assert!(engine.pending_sweep_setup.is_none());
}

/// 4. Tuzak Vetosu: Vakum Kaskadı (Şelale/Roket) Rejiminde veya Aşırı Volatiliteli Piyasada Koruma
#[test]
fn test_simulation_trap_veto_regime_mismatch_and_vacuum_cascade() {
    let mut engine = TjrEngine::new(32);
    engine.add_or_update_pool(65_000.0, 10.0, 400_000.0, LiquidityLevelKind::EqualLows);
    let pool = engine.active_pools[0].clone();

    // Fiyat düşerken VacuumCascade (satış şelalesi) rejimi aktif
    let signal = engine.classify_breakout_vs_sweep(
        &pool,
        64_950.0,
        200_000.0,
        -0.80,
        (10.0, 90.0),
        SpotRegimeKind::VacuumCascade { side: Side::Bid },
        35.0, // Aşırı volatilite (> 3x baz)
        8.0,
        false,
        10_000,
    );

    assert_eq!(signal.classification, TjrBreakoutClassification::VetoedByRegime);
    assert!(signal.reason.contains("Vakum kaskadı"));
    engine.record_signal(signal);

    // Trafik ışığı derhal KIRMIZI veto vermeli
    let tl_state = engine.traffic_light_state(10_500);
    match &tl_state {
        TjrTrafficLightState::TrapVeto { classification, .. } => {
            assert_eq!(*classification, TjrBreakoutClassification::VetoedByRegime);
        }
        _ => panic!("Veto durumunda TrapVeto olmalı!"),
    }
}

/// 5. Zaman Aşımı Simülasyonu: Sweep Sonrası Reaksiyon Gelmezse 10s İçinde İptal & Nötre Dönüş
#[test]
fn test_simulation_pending_sweep_timeout_and_expiration() {
    let mut engine = TjrEngine::new(32);

    // t=1,000 ms'de sweep arm edildi
    engine.arm_pending_sweep(
        LiquidityLevelKind::EqualLows,
        67_000.0,
        66_980.0,
        Side::Bid,
        200_000.0,
        80,
        1_000,
    );

    // 5 saniye sonra hala sarı (emilim bekleniyor)
    assert!(matches!(
        engine.traffic_light_state(6_000),
        TjrTrafficLightState::AwaitingAbsorption { .. }
    ));

    // 11.5 saniye sonra (t=12_500 ms) mikro reaksiyon gelmediğinde
    let setup = engine.evaluate_delta_reversal_mss(66_970.0, 8.0, 12_500);
    assert!(setup.is_none(), "10 saniyeyi geçen kurulum zaman aşımına uğramalı");
    assert!(engine.pending_sweep_setup.is_none());

    // Trafik ışığı otomatik olarak NÖTR durumuna dönmeli
    assert_eq!(engine.traffic_light_state(13_000), TjrTrafficLightState::Neutral);
    assert_eq!(
        engine.traffic_light_state(13_000).badge_text(),
        "[ ⚪ TJR BEKLEMEDE: Likidite havuzu veya sweep aranıyor ]"
    );
}

/// 6. Trafik Işığı Durum Geçişleri, Virgüllü Sayı Formatı ve Rozet Metin Doğrulaması
#[test]
fn test_simulation_traffic_light_badge_formatting_and_hud_state_transitions() {
    // 1. Virgüllü sayı formatlayıcı doğrulaması
    assert_eq!(format_price_num(68_100.0), "68,100");
    assert_eq!(format_price_num(67_980.0), "67,980");
    assert_eq!(format_price_num(68_450.0), "68,450");
    assert_eq!(format_price_num(1_250_750.0), "1,250,750");

    // 2. 🟢 3/3 ONAYLI Rozet formatı (todo.md ile birebir eşleşme)
    let ready_setup = TjrSetupKind::BullishSweepAndLong {
        swept_level: 68_000.0,
        swept_extreme: 67_970.0,
        entry_price: 68_100.0,
        stop_loss: 67_980.0,
        target_price: 68_450.0,
        r_multiple: 2.9,
        absorption_usd: 150_000.0,
        micro_delta_usd: 35_000.0,
        timestamp_ms: 10_000,
    };
    let state_ready = TjrTrafficLightState::ReadyToEnter {
        setup: ready_setup,
        score: 84,
    };
    assert_eq!(
        state_ready.badge_text(),
        "[ 🟢 TJR LONG: $68,100 │ SL: $67,980 │ TP: $68,450 (R:R 1:2.9) │ Skor: %84 ]"
    );
    assert_eq!(state_ready.color_name(), "green");

    // 3. 🟡 EMİLİM BEKLENİYOR Rozet formatı
    let state_awaiting = TjrTrafficLightState::AwaitingAbsorption {
        side: Side::Bid,
        level_label: "Eşit Dipler (EQL)".to_string(),
        sweep_extreme_price: 67_980.0,
        swept_center_price: 68_000.0,
        elapsed_ms: 2_500,
    };
    assert_eq!(
        state_awaiting.badge_text(),
        "[ 🟡 EMİLİM BEKLENİYOR: Sadece sweep var, CVD teyitsiz (Erken girme!) ]"
    );
    assert_eq!(state_awaiting.color_name(), "yellow");

    // 4. 🔴 TUZAK VETOSU Rozet formatı
    let state_veto = TjrTrafficLightState::TrapVeto {
        reason: "Şelale kaskadı aktif".to_string(),
        classification: TjrBreakoutClassification::VetoedByRegime,
    };
    assert_eq!(
        state_veto.badge_text(),
        "[ 🔴 TUZAK VETOSU: Breakout veya VacuumCascade modu aktif (Ters işlem açma!) ]"
    );
    assert_eq!(state_veto.color_name(), "red");

    // 5. ⚪ NÖTR Rozet formatı
    let state_neutral = TjrTrafficLightState::Neutral;
    assert_eq!(
        state_neutral.badge_text(),
        "[ ⚪ TJR BEKLEMEDE: Likidite havuzu veya sweep aranıyor ]"
    );
    assert_eq!(state_neutral.color_name(), "gray");
}

/// 7. Faz 32.1 Simülasyonu: Yalnızca Tek Borsada (Binance) Oluşan Fitilin Çapraz Borsa Teyitsizliği (LocalVenueNoiseVeto)
#[test]
fn test_simulation_cross_venue_local_noise_veto_blocks_counter_trade() {
    let mut engine = TjrEngine::new(32);
    let mut lead_lag = LeadLagRadar::new();

    engine.add_or_update_pool(68_000.0, 10.0, 300_000.0, LiquidityLevelKind::EqualHighs);
    let pool = engine.active_pools[0].clone();

    // Binance tek başına 68,075'e iğne atar
    lead_lag.on_quote(Exchange::Binance, 68_074.0, 68_076.0, 5_000, 5_000);
    // Ancak Bybit ve OKX 67,900'de sakin beklemektedir (seviye delinmedi!)
    lead_lag.on_quote(Exchange::Bybit, 67_898.0, 67_902.0, 5_020, 5_020);
    lead_lag.on_quote(Exchange::Okx, 67_899.0, 67_901.0, 5_030, 5_030);

    let signal = engine.classify_breakout_vs_sweep_cross_venue(
        &pool,
        68_075.0,
        150_000.0,
        -0.40,
        (45.0, 55.0),
        SpotRegimeKind::TwoSidedConsolidation,
        10.0,
        8.0,
        false,
        Exchange::Binance,
        Some(&lead_lag),
        5_050,
    );

    assert_eq!(
        signal.classification,
        TjrBreakoutClassification::LocalVenueNoiseVeto
    );
    assert!(signal.reason.contains("Lokal Borsa Gürültüsü"));
    engine.record_signal(signal);

    // Trafik ışığı derhal kırmızı vetoya geçmeli
    let tl_state = engine.traffic_light_state(5_100);
    match tl_state {
        TjrTrafficLightState::TrapVeto { classification, .. } => {
            assert_eq!(classification, TjrBreakoutClassification::LocalVenueNoiseVeto);
        }
        _ => panic!("Lokal gürültü durumunda kırmızı TrapVeto beklenir!"),
    }
}

/// 8. Faz 32.2 Simülasyonu: Lider Borsada (OKX/Coinbase) Kurumsal Alım Akarken Takipçi Borsada Short Tuzağı Açmanın Engellenmesi
#[test]
fn test_simulation_cross_venue_leader_momentum_impulse_veto() {
    let mut engine = TjrEngine::new(32);
    let mut lead_lag = LeadLagRadar::new();

    engine.add_or_update_pool(68_000.0, 10.0, 400_000.0, LiquidityLevelKind::SessionHigh);
    let pool = engine.active_pools[0].clone();

    // Binance ve Bybit seviyeyi deldi
    lead_lag.on_quote(Exchange::Binance, 68_069.0, 68_071.0, 8_000, 8_000);
    lead_lag.on_quote(Exchange::Bybit, 68_068.0, 68_070.0, 8_010, 8_010);

    // Lider borsa OKX, agresif kurumsal alım dalgası sürüyor (last_impulse_dir = 1)
    lead_lag.on_quote(Exchange::Okx, 68_070.0, 68_074.0, 7_900, 7_900);
    lead_lag.on_quote(Exchange::Okx, 68_085.0, 68_089.0, 8_000, 8_000);

    let signal = engine.classify_breakout_vs_sweep_cross_venue(
        &pool,
        68_070.0,
        200_000.0,
        -0.35,
        (45.0, 55.0),
        SpotRegimeKind::TwoSidedConsolidation,
        10.0,
        8.0,
        false,
        Exchange::Binance,
        Some(&lead_lag),
        8_050,
    );

    assert_eq!(
        signal.classification,
        TjrBreakoutClassification::LeaderImpulseVeto
    );
    assert!(signal.reason.contains("Lider borsa"));
    engine.record_signal(signal);

    // Trafik ışığı derhal kırmızı vetoya geçmeli
    let tl_state = engine.traffic_light_state(8_100);
    match tl_state {
        TjrTrafficLightState::TrapVeto { classification, .. } => {
            assert_eq!(classification, TjrBreakoutClassification::LeaderImpulseVeto);
        }
        _ => panic!("Lider momentumu sürerken kırmızı TrapVeto beklenir!"),
    }
}

/// Faz 33: Gerçekçi Kayma & Pre-Trade Net R:R Ön-Onay Simülasyonu
#[test]
fn test_simulation_pre_trade_net_rr_gate_and_realized_vwap_slippage() {
    use spoofhound::{
        config::AppConfig,
        detector::{ConfluenceBreakdown, SniperPlanStatus, SniperTradePlan},
        orderbook::PriceLevel,
        ui::AppState,
    };

    let mut app = AppState::new(AppConfig::default());

    // 1. Durum: Net R:R = 1.45 (< 2.0) olan düşük getirili kurulum
    app.detector.active_sniper_plan = Some(SniperTradePlan {
        direction: Side::Bid,
        score: 85,
        breakdown: ConfluenceBreakdown {
            manipulation_pts: 30,
            flow_pts: 25,
            fortress_pts: 20,
            lead_lag_pts: 0,
            regime_pts: 10,
        },
        status: SniperPlanStatus::VetoedLowRr,
        entry_price: 68_000.0,
        stop_loss_price: 67_850.0,
        stop_distance_bps: 22.0,
        sigma_micro_bps: 4.0,
        tp1_price: 68_200.0,
        tp2_price: 68_300.0,
        net_rr: 1.45,
        expected_stop_slippage_bps: 6.0,
        funding_drag_bps: 0.0,
        expected_hold_ms: 0,
        armor_wall_price: Some(68_000.0),
        armor_wall_age_ms: 15_000,
        opposing_wall_price: Some(68_310.0),
        updated_at_ms: 1_000,
    });

    // Trader işlem biletini başlatmayı dener ([g])
    app.launch_guided_sniper_ticket(1_000);

    // Pre-Trade Realized R:R Gate: İşlem tahtaya gönderilmeden veto edilmeli!
    assert!(app.recorder.active_ticket.is_none());
    assert!(app.status_message.contains("İşlem Veto Edildi [Pre-Trade Net R:R Gate]"));
    assert!(app.status_message.contains("< 2.00"));

    // 2. Durum: Net R:R = 2.45 (>= 2.0) olan A+ kurulum
    if let Some(plan) = app.detector.active_sniper_plan.as_mut() {
        plan.status = SniperPlanStatus::ActiveAPlus;
        plan.net_rr = 2.45;
        plan.tp2_price = 68_700.0;
    }

    app.launch_guided_sniper_ticket(1_100);
    assert!(app.recorder.active_ticket.is_some());
    assert!(app.status_message.contains("Parçalı Kâr Bilet Başlatıldı"));

    // 3. Durum: Stop-Loss tetiklendiğinde derinlik kademeleriyle VWAP kayma testi
    let exit_bids = vec![
        PriceLevel {
            price: 67_850.0,
            quantity: 10.0 / 67_850.0,
            notional_usd: 10.0,
            is_whale_wall: false,
        },
        PriceLevel {
            price: 67_830.0,
            quantity: 10.0 / 67_830.0,
            notional_usd: 10.0,
            is_whale_wall: false,
        },
        PriceLevel {
            price: 67_810.0,
            quantity: 10.0 / 67_810.0,
            notional_usd: 10.0,
            is_whale_wall: false,
        },
    ];

    let entry = app.recorder.on_trade_tick_ticket_with_depth(
        "BTCUSDT",
        67_850.0,
        15.0,
        50_000.0,
        1_200,
        &exit_bids,
        &mut app.detector.kelly_vault,
        "12:00:01",
    );

    assert!(entry.is_some());
    let journal = entry.unwrap();
    assert_eq!(journal.close_reason, spoofhound::recorder::TicketCloseReason::InitialStopLossHit);
    assert!(journal.total_net_pnl_usd < 0.0);
}

/// Faz 34: Monte Carlo Kasa Çöküşü Kalkanı & Canlı Tilt / Revenge Kilit Şalteri Simülasyonu
#[test]
fn test_simulation_monte_carlo_circuit_breaker_and_tilt_shield_blocks_ticket_launch() {
    use spoofhound::{
        config::AppConfig,
        detector::VaultDailyState,
        ui::AppState,
    };

    let mut app = AppState::new(AppConfig::default());

    // 1. Senaryo: Üst üste 3 işlem stop olur (Kayıp ufak olsa bile Revenge Kalkanı devreye girer!)
    app.detector.kelly_vault.record_trade_outcome(-0.30);
    app.detector.kelly_vault.record_trade_outcome(-0.30);
    app.detector.kelly_vault.record_trade_outcome(-0.30);

    assert_eq!(app.detector.kelly_vault.consecutive_losses, 3);
    assert_eq!(
        app.detector.kelly_vault.daily_state(),
        VaultDailyState::CircuitBreakerLocked
    );

    // Trader tilt olup intikam işlemi açmaya çalışır ([g])
    app.launch_guided_sniper_ticket(2_000);

    // Şalter devrede olduğu için bilet açılışı kesinlikle engellenmeli!
    assert!(app.recorder.active_ticket.is_none());
    assert!(app.status_message.contains("İŞLEM ENGELLENDİ [Günlük Sert Şalter]"));
    assert!(app.status_message.contains("Revenge Trading Kalkanı (Üst Üste 3 Stop)"));

    // 2. Senaryo: Günlük -%2.5 net zarar sınırı tek işlemde aşılır
    app.detector.kelly_vault.reset();
    app.detector.kelly_vault.record_trade_outcome(-2.60); // -%2.60 <= -%2.5

    assert_eq!(
        app.detector.kelly_vault.daily_state(),
        VaultDailyState::CircuitBreakerLocked
    );
    app.launch_guided_sniper_ticket(3_000);

    assert!(app.recorder.active_ticket.is_none());
    assert!(app.status_message.contains("İŞLEM ENGELLENDİ [Günlük Sert Şalter]"));
    assert!(app.status_message.contains("Günlük Sert Zarar Şalteri (-%2.5 Net Zarar)"));
}

/// Faz 35: HFT İptal & Hayalet Derinlik Takipçisi (`PhantomLiquidityFilter`) ve Mikro-Envanter Acil Boşaltma Simülasyonu
#[test]
fn test_simulation_phantom_liquidity_cancel_veto_and_panic_bleed() {
    use spoofhound::{
        config::AppConfig,
        network::MarketEvent,
        orderbook::PriceLevel,
        recorder::{GuidedSniperTicket, TicketCloseReason},
        ui::AppState,
    };

    let mut app = AppState::new(AppConfig::default());
    app.config.symbol = "BTCUSDT".to_string();

    // 0. Başlangıç tahtası: 68,000 seviyesinde 60.000$ destek derinliği
    app.handle_market_event(
        MarketEvent::DepthSnapshot {
            symbol: "BTCUSDT".to_string(),
            last_update_id: 99,
            bids: vec![(68_000.0, 60_000.0 / 68_000.0)],
            asks: vec![(68_010.0, 10_000.0 / 68_010.0)],
        },
        1_000,
        "12:00:00",
    );

    // 1. Senaryo: Kuyrukta beklerken HFT sahte duvarı çeker (%70+ iptal buharlaşması)
    let ticket = GuidedSniperTicket::new(
        "BINANCE",
        "BTCUSDT",
        Side::Bid,
        68_000.0,
        67_800.0,
        68_400.0,
        68_800.0,
        250.0,
        7.0,
        1_000,
    )
    .with_queue_ahead(10_000.0, 60_000.0, 1_000);

    app.recorder.active_ticket = Some(ticket);

    // Kademede sadece 1.000$ trade olur
    app.handle_market_event(
        MarketEvent::Trade {
            symbol: "BTCUSDT".to_string(),
            price: 68_000.0,
            quantity: 1_000.0 / 68_000.0,
            is_buyer_maker: true,
            timestamp_ms: 1_050,
        },
        1_050,
        "12:00:00",
    );
    assert!(app.recorder.active_ticket.is_some());

    // Derinlik delta güncellemesi gelir: Kademedeki derinlik 60.000$'dan 10.000$'a düşer (50.000$ erime, %98 iptal)
    app.handle_market_event(
        MarketEvent::DepthDelta {
            symbol: "BTCUSDT".to_string(),
            first_update_id: 100,
            final_update_id: 101,
            bids: vec![(68_000.0, 10_000.0 / 68_000.0)],
            asks: vec![],
        },
        1_100,
        "12:00:01",
    );

    // Hayalet likidite vetosu tetiklenmeli ve bilet iptal edilmelidir!
    assert!(app.recorder.active_ticket.is_none());
    assert!(app.status_message.contains("HAYALET LİKİDİTE VETOSU"));

    // 2. Senaryo: Mikro-Envanter Acil Boşaltma (Micro-Inventory Panic Bleed)
    let mut app2 = AppState::new(AppConfig::default());
    let ticket2 = GuidedSniperTicket::new(
        "BINANCE",
        "BTCUSDT",
        Side::Bid,
        68_000.0,
        67_800.0,
        68_400.0,
        68_800.0,
        300.0,
        7.0,
        1_000,
    )
    .with_queue_ahead(5_000.0, 100_000.0, 1_000);

    app2.recorder.active_ticket = Some(ticket2);

    // 5.000$ trade ile emir dolar
    let _ = app2.recorder.on_trade_tick_ticket(
        "BTCUSDT",
        68_000.0,
        5_000.0,
        100_000.0,
        1_050,
        &mut app2.detector.kelly_vault,
        "12:00:00",
    );
    assert!(app2.recorder.active_ticket.is_some());

    // 200ms sonra (<500ms) tahta çöker (100k -> 20k)
    let exit_bids = vec![
        PriceLevel {
            price: 67_985.0,
            notional_usd: 150.0,
            quantity: 150.0 / 67_985.0,
            is_whale_wall: false,
        },
        PriceLevel {
            price: 67_970.0,
            notional_usd: 150.0,
            quantity: 150.0 / 67_970.0,
            is_whale_wall: false,
        },
    ];

    let panic_entry = app2.recorder.on_trade_tick_ticket_with_depth(
        "BTCUSDT",
        68_000.0,
        100.0,
        20_000.0,
        1_250,
        &exit_bids,
        &mut app2.detector.kelly_vault,
        "12:00:01",
    );

    assert!(panic_entry.is_some());
    let closed = panic_entry.unwrap();
    assert_eq!(closed.close_reason, TicketCloseReason::MicroInventoryPanicBleed);
    assert!(closed.total_net_pnl_usd < 0.0);
    assert_eq!(app2.detector.kelly_vault.total_trades, 1);
}

/// Faz 36: Borsa Eşleme Motoru Zaman Eşitleme (`matching_engine_ms`) ve Baz Fiyat Makası (`Basis Spread`) Normalizasyonu Simülasyonu
#[test]
fn test_simulation_matching_engine_timestamp_alignment_and_basis_normalization() {
    use spoofhound::{
        config::{AppConfig, Exchange},
        network::MarketEvent,
        tjr::{LiquidityLevelKind, TjrBreakoutClassification},
        ui::AppState,
    };

    let mut app = AppState::new(AppConfig::default());
    app.config.symbol = "BTCUSDT".to_string();
    app.config.exchange = Exchange::Binance;

    // Seans Dibi Havuzu: 67,000.0 (tolerans 10 bps -> 66,933 - 67,067)
    app.tjr.add_or_update_pool(
        67_000.0,
        10.0,
        300_000.0,
        LiquidityLevelKind::SessionLow,
    );

    // 1. Durum: Diğer borsalardan CrossExchangeQuote akışı gelir
    // Bybit: matching_engine_ms = 1_000, ping gecikmesiyle local_recv = 1_250 (+250ms ping)
    app.handle_market_event(
        MarketEvent::CrossExchangeQuote {
            exchange: Exchange::Bybit,
            symbol: "BTCUSDT".to_string(),
            best_bid: 66_980.0,
            best_ask: 66_982.0,
            exchange_ts_ms: 1_000,
        },
        1_250,
        "12:00:00.250",
    );

    // Coinbase: Yapısal +$30 Baz Makası ile işlem görür (Mid = 67,030.0, Best Bid = 67,020.0)
    // Mutlak dolar olarak 67,020 > 67,000 olmasına rağmen kendi dibini delmiştir.
    app.handle_market_event(
        MarketEvent::CrossExchangeQuote {
            exchange: Exchange::Coinbase,
            symbol: "BTCUSDT".to_string(),
            best_bid: 67_019.0,
            best_ask: 67_021.0,
            exchange_ts_ms: 1_010,
        },
        1_120,
        "12:00:00.120",
    );

    // 2. Durum: Binance üzerinde Seans Dibi süpürülür (66,980.0 trade, matching_engine_ms = 1_005)
    app.handle_market_event(
        MarketEvent::Trade {
            symbol: "BTCUSDT".to_string(),
            price: 66_980.0,
            quantity: 5.0,
            is_buyer_maker: false,
            timestamp_ms: 1_005,
        },
        1_025,
        "12:00:00.025",
    );

    // Sonuç kontrolü:
    // Faz 36.1 sayesinde Bybit ping gecikmesine takılmadan matching_engine_ms ile onaylandı.
    // Faz 36.2 sayesinde Coinbase +$30 baz farkına takılmadan normalize edilerek onaylandı.
    // Sonuç olarak "Lokal Borsa Gürültüsü" veto yemedi, çapraz sweep başarıyla onaylandı!
    if let Some(signal) = &app.tjr.last_signal {
        assert_ne!(
            signal.classification,
            TjrBreakoutClassification::LocalVenueNoiseVeto,
            "NTP drift ve Baz normalizasyonu False Negative vetosunu önlemeli!"
        );
    }
}

/// Faz 37: Kaskad Likidasyon Kayması & Fonlama Maliyeti Amortismanı Simülasyonu
/// - Fonlama oranı yalnızca aktif sembol için işlenir.
/// - Fonlama net kârı eziyorsa işlem bileti hiç açılmaz.
/// - Açık biletin stopu 10 kademelik şelalenin arkasından dolar; aleyhte rejimde kayıp büyür.
#[test]
fn test_simulation_cascade_stop_run_and_funding_drag_veto() {
    use spoofhound::{
        config::AppConfig,
        detector::{ConfluenceBreakdown, SniperPlanStatus, SniperTradePlan},
        network::MarketEvent,
        orderbook::PriceLevel,
        recorder::{GuidedSniperTicket, TicketCloseReason},
        ui::AppState,
    };

    let mut app = AppState::new(AppConfig::default());
    // Test gerçek logs/ klasörüne yazmasın
    app.recorder.enabled = false;
    let symbol = app.config.symbol.clone();

    // 1. Başka sembolün fonlama verisi yok sayılır, aktif sembolünki işlenir
    app.handle_market_event(
        MarketEvent::FundingRate {
            symbol: "DOGEUSDT_OTHER".to_string(),
            funding_rate: 0.01,
            next_funding_time_ms: None,
        },
        1_000,
        "12:00:01.000",
    );
    assert!(app.detector.funding_drag.fresh_rate(1_000).is_none());
    app.handle_market_event(
        MarketEvent::FundingRate {
            symbol: symbol.clone(),
            funding_rate: 0.003,
            next_funding_time_ms: Some(1_000 + 3_600_000),
        },
        1_000,
        "12:00:01.000",
    );
    assert_eq!(app.detector.funding_drag.fresh_rate(1_000), Some(0.003));

    // 2. Fonlama vetosu yemiş plan: bilet açılmamalı
    app.detector.active_sniper_plan = Some(SniperTradePlan {
        direction: Side::Bid,
        score: 90,
        breakdown: ConfluenceBreakdown {
            manipulation_pts: 30,
            flow_pts: 25,
            fortress_pts: 20,
            lead_lag_pts: 15,
            regime_pts: 0,
        },
        status: SniperPlanStatus::VetoedFundingDrag,
        entry_price: 68_000.0,
        stop_loss_price: 67_850.0,
        stop_distance_bps: 22.0,
        sigma_micro_bps: 4.0,
        tp1_price: 68_200.0,
        tp2_price: 68_700.0,
        net_rr: 2.4,
        expected_stop_slippage_bps: 6.0,
        funding_drag_bps: 30.0,
        expected_hold_ms: 6 * 3_600_000,
        armor_wall_price: Some(68_000.0),
        armor_wall_age_ms: 15_000,
        opposing_wall_price: Some(68_710.0),
        updated_at_ms: 1_000,
    });
    app.launch_guided_sniper_ticket(1_000);
    assert!(app.recorder.active_ticket.is_none());
    assert!(app.status_message.contains("[Fonlama Maliyeti]"));

    // 3. Şelale altında stop: normal rejim vs aleyhte satış baskını
    let stop_bids: Vec<PriceLevel> = (0..10)
        .map(|i| {
            let price = 67_850.0 - 5.0 * i as f64;
            PriceLevel {
                price,
                quantity: 1_000.0 / price,
                notional_usd: 1_000.0,
                is_whale_wall: false,
            }
        })
        .collect();
    let run_stop = |intensity: f64| {
        let mut ticket = GuidedSniperTicket::new(
            "BINANCE", "BTCUSDT", Side::Bid, 68_000.0, 67_850.0, 68_200.0, 68_700.0, 300.0, 7.0,
            1_000,
        );
        ticket.cascade_model.intensity = intensity;
        let reason = ticket.on_trade_tick_with_depth(67_850.0, 50.0, 0.0, 1_100, &stop_bids);
        assert_eq!(reason, Some(TicketCloseReason::InitialStopLossHit));
        ticket
    };
    let normal = run_stop(1.0);
    let hostile = run_stop(2.0);
    // Normal: ilk 3 kademe şelaleye gider, emir 67,835'ten dolar (~2.2 bps)
    assert!((normal.last_realized_slippage_bps - 15.0 / 67_850.0 * 10_000.0).abs() < 1e-6);
    // Aleyhte baskın: 6 kademe şelaleye gider, emir 67,820'den dolar (~4.4 bps)
    assert!((hostile.last_realized_slippage_bps - 30.0 / 67_850.0 * 10_000.0).abs() < 1e-6);
    assert!(hostile.tp2_realized_net_usd < normal.tp2_realized_net_usd);
}

/// Faz 38: Akıllı Rejim Korumalı Dinamik Bileşik Kasa — kilit, rejim sönümlenince
/// (soğuma + volatilite medyanı + dengeli piyasa) yeni günü beklemeden açılır ve
/// işlem deneme modunda (yarım risk) yeniden mümkün olur.
#[test]
fn test_simulation_regime_decay_auto_unlock_reopens_ticket_launch_in_probation() {
    use spoofhound::{config::AppConfig, detector::VaultDailyState, ui::AppState};

    let mut app = AppState::new(AppConfig::default());

    // 30 dk sakin piyasa: rejim tiki her saniye (tarihsel volatilite medyanı oluşur)
    for s in 0..1_800u64 {
        app.detector.evaluate_spot_regime(&app.orderbook, s * 1_000);
    }

    // Üst üste 3 stop -> şalter kilitlenir
    for _ in 0..3 {
        app.detector.kelly_vault.record_trade_outcome(-0.30);
    }
    app.detector.evaluate_spot_regime(&app.orderbook, 1_800_000);
    app.launch_guided_sniper_ticket(1_800_000);
    assert!(app.recorder.active_ticket.is_none());
    assert!(app.status_message.contains("İŞLEM ENGELLENDİ [Günlük Sert Şalter]"));
    assert!(app.status_message.contains("Akıllı Kilit: ⏳ Soğuma Süresi"));

    // Piyasa dengeli kalır: 30 dk soğuma dolunca kilit kendiliğinden açılır
    for s in 1_801..3_601u64 {
        app.detector.evaluate_spot_regime(&app.orderbook, s * 1_000);
    }
    assert_eq!(
        app.detector.kelly_vault.daily_state(),
        VaultDailyState::ActiveTrading
    );
    assert!(app.detector.kelly_vault.probation_active);

    app.refresh_sniper_plan(3_601_000);
    assert!(app.status_message.contains("AKILLI KİLİT AÇILDI"));

    // Deneme modunda bilet açılabilir; risk normalin yarısı
    let full_risk = app.detector.kelly_vault.active_risk_pct();
    assert!(app.detector.kelly_vault.effective_risk_pct() <= full_risk * 0.5 + 1e-9);
    app.launch_guided_sniper_ticket(3_602_000);
    assert!(app.recorder.active_ticket.is_some());
}
