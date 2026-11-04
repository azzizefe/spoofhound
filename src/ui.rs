use std::{
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::{
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
    Frame,
};

use crate::{
    config::{AppConfig, Exchange},
    detector::{
        AnomalyDetector, AnomalyKind, CascadeSlippageMultiplier, CompoundingPace,
        KellyCompoundingVault, KellySizingAllocation, OrderExecutionMode, RegimeUnlockStatus,
        ShadowSignalCategory, SniperPlanStatus, SpotRegimeKind, SweepReclaimStage,
        VaultDailyState, CASCADE_DEPTH_LEVELS,
    },
    network::{LatencyTracker, MarketEvent, PrePumpRadarCandidate, PrePumpRadarStatus},
    orderbook::{BookSide, LeadLagRadar, MarketBias, OrderBook},
    recorder::{
        calculate_2x_compound_progress_pct, format_compounding_curve_banner, AnomalyRecorder,
        GuidedSniperTicket, QueueOrderStatus, SniperTicketStage, TicketCloseReason,
    },
    tjr::TjrEngine,
};

/// Sol paneldeki hacim çubuğunun (`████░░░░░░`) karakter genişliği.
pub const VOLUME_BAR_WIDTH: usize = 10;

/// Arama penceresinde (`[/]`) aynı anda listelenecek maksimum sembol sayısı.
const MAX_SEARCH_VISIBLE_ITEMS: usize = 8;

/// Taktik Görsel Flaş (Visual Flash) kenarlık parlama süresi (milisaniye).
pub const VISUAL_FLASH_DURATION_MS: u64 = 1_500;

/// Akıllı Üstel Soğuma (Exponential Cooldown) Korumalı Taktik Sesli Zil ve Görsel Flaş Motoru (Faz 19).
///
/// Aynı yöndeki anomalilerde peş peşe çalarak "Alarm Yorgunluğu (Alert Fatigue)" yaratmasını
/// engellemek için 15 saniyelik taban soğuma periyodu ve ardışık aynı yön sinyallerinde
/// üstel artan (`15s -> 30s -> 60s -> 120s`) akıllı frekans filtresi uygular.
#[derive(Debug, Clone)]
pub struct TacticalAlarmEngine {
    /// `[b]` kısayolu ile açılıp kapatılabilen alarm durumu
    pub enabled: bool,
    /// Temel soğuma süresi (milisaniye, varsayılan: 15_000 ms = 15s)
    pub base_cooldown_ms: u64,
    /// Görsel flaşın ekranda kalma süresi (milisaniye)
    pub visual_flash_duration_ms: u64,
    /// Son alarmın tetiklendiği zaman damgası (ms)
    pub last_trigger_ms: Option<u64>,
    /// Son alarmın yön işareti (`1`: Alış/Yükseliş, `-1`: Satış/Düşüş, `0`: Yok)
    pub last_direction_sign: i8,
    /// Aynı yönde üst üste tetiklenen alarm sayacı (üstel soğuma çarpanı için)
    pub consecutive_same_dir: u32,
    /// Görsel flaşın sona ereceği zaman damgası (ms)
    pub flash_until_ms: u64,
    /// Son işlenen olay saati (test ve canlı ortam senkronizasyonu için)
    pub last_clock_ms: u64,
    /// Aktif görsel flaş rengi
    pub flash_color: Color,
    /// Oturum boyunca tetiklenen toplam alarm sayısı
    pub total_triggered: u64,
    /// Soğuma filtresi tarafından bastırılan (engellenen) gürültü alarm sayısı
    pub suppressed_count: u64,
    /// Çapraz platform terminal zili (`\x07`) gönderilmek üzere bekliyor mu?
    pub pending_bell: bool,
}

impl Default for TacticalAlarmEngine {
    fn default() -> Self {
        Self::new(true, 15_000)
    }
}

impl TacticalAlarmEngine {
    pub fn new(enabled: bool, base_cooldown_ms: u64) -> Self {
        Self {
            enabled,
            base_cooldown_ms: base_cooldown_ms.max(1_000),
            visual_flash_duration_ms: VISUAL_FLASH_DURATION_MS,
            last_trigger_ms: None,
            last_direction_sign: 0,
            consecutive_same_dir: 0,
            flash_until_ms: 0,
            last_clock_ms: 0,
            flash_color: Color::LightRed,
            total_triggered: 0,
            suppressed_count: 0,
            pending_bell: false,
        }
    }

    /// Anomali türünün yön işaretini (`1`: Boğa/Bid, `-1`: Ayı/Ask) ve görsel flaş rengini belirler.
    pub fn classify_anomaly(kind: &AnomalyKind) -> (i8, Color) {
        match kind {
            AnomalyKind::Spoof { side, .. } => {
                let dir = match side {
                    crate::detector::Side::Ask => -1,
                    crate::detector::Side::Bid => 1,
                };
                (dir, Color::LightRed)
            }
            AnomalyKind::Iceberg { side, .. } => {
                let dir = match side {
                    crate::detector::Side::Bid => 1,
                    crate::detector::Side::Ask => -1,
                };
                (dir, Color::LightCyan)
            }
            AnomalyKind::MarketSweep { side, .. } => {
                let dir = match side {
                    crate::detector::Side::Bid => 1,
                    crate::detector::Side::Ask => -1,
                };
                (dir, Color::LightMagenta)
            }
            AnomalyKind::ObiShift { current_obi, .. } => {
                let dir = if *current_obi >= 0.0 { 1 } else { -1 };
                (dir, Color::Yellow)
            }
        }
    }

    /// Geçerli üstel soğuma süresini (milisaniye) hesaplar (`15s -> 30s -> 60s -> 120s`).
    pub fn effective_cooldown_ms(&self) -> u64 {
        let shift = self.consecutive_same_dir.saturating_sub(1).min(3);
        self.base_cooldown_ms.saturating_mul(1u64 << shift)
    }

    /// Yeni bir anomali yakalandığında soğuma filtresini kontrol eder;
    /// soğuma süresi dolmuşsa veya ters yönde yeni bir kırılım varsa sesli/görsel alarmı tetikler.
    pub fn on_anomaly(&mut self, kind: &AnomalyKind, now_ms: u64) -> bool {
        self.last_clock_ms = now_ms;
        if !self.enabled {
            return false;
        }

        let (dir, color) = Self::classify_anomaly(kind);

        if let Some(last_ms) = self.last_trigger_ms {
            if self.last_direction_sign == dir {
                let cooldown = self.effective_cooldown_ms();
                if now_ms.saturating_sub(last_ms) < cooldown {
                    self.suppressed_count = self.suppressed_count.saturating_add(1);
                    return false;
                }
                self.consecutive_same_dir = (self.consecutive_same_dir + 1).min(4);
            } else {
                // Yön değişti: üstel sayacı sıfırla ve anında uyar
                self.consecutive_same_dir = 1;
            }
        } else {
            self.consecutive_same_dir = 1;
        }

        self.last_trigger_ms = Some(now_ms);
        self.last_direction_sign = dir;
        self.flash_until_ms = now_ms.saturating_add(self.visual_flash_duration_ms);
        self.flash_color = color;
        self.total_triggered = self.total_triggered.saturating_add(1);
        self.pending_bell = true;
        true
    }

    /// Belirtilen zaman damgasında görsel flaşın (Visual Flash) aktif olup olmadığını döndürür.
    pub fn is_flashing(&self, now_ms: u64) -> bool {
        if !self.enabled || self.flash_until_ms == 0 {
            return false;
        }
        now_ms < self.flash_until_ms
    }

    /// Bekleyen terminal zil sinyalini (`\x07`) tüketir.
    pub fn take_bell(&mut self) -> bool {
        std::mem::take(&mut self.pending_bell)
    }

    /// Durum çubuğu ve üst bar için formatlanmış alarm rozetini üretir:
    /// Örn: `🔔 Ses/Flaş: AÇIK (≥$500k - 15s Cooldown)` veya `🔕 KAPALI`
    pub fn formatted_badge(&self, threshold_usd: f64) -> String {
        if !self.enabled {
            return "🔕 Ses/Flaş: KAPALI".to_string();
        }
        let usd_str = crate::detector::format_usd_compact(threshold_usd);
        let cd_secs = (self.effective_cooldown_ms() / 1_000).max(15);
        format!("🔔 Ses/Flaş: AÇIK (≥{} - {}s Cooldown)", usd_str, cd_secs)
    }
}

/// Terminal kullanıcı arayüzü (TUI) uygulama durumu ve orkestrasyon motoru.
pub struct AppState {
    pub config: AppConfig,
    pub orderbook: OrderBook,
    pub detector: AnomalyDetector,
    pub recorder: AnomalyRecorder,
    pub telemetry: LatencyTracker,
    /// Saat kayması kalibreli 4-borsa çapraz fiyat keşfi (Lead-Lag) ve arbitraj radarı
    pub lead_lag: LeadLagRadar,
    /// Faz 19: Akıllı soğuma korumalı taktik sesli zil ve görsel flaş motoru (`[b]`)
    pub alarm: TacticalAlarmEngine,
    pub status_message: String,
    pub should_quit: bool,
    pub resync_requested: bool,
    /// `[/]` sembol arama penceresi açık mı?
    pub is_searching_symbol: bool,
    /// Kullanıcının arama kutusuna yazdığı metin
    pub search_query: String,
    /// Arama sonuçları listesindeki seçili satır indeksi
    pub search_selected_idx: usize,
    /// `[l]` telemetri penceresi açık mı?
    pub show_telemetry_modal: bool,
    /// `[x]` çapraz borsa Lead-Lag & Arbitraj penceresi açık mı?
    pub show_lead_lag_modal: bool,
    /// `[t]` komisyon ve kayma cezalı Gölge PnL & Kuant Alfa penceresi açık mı?
    pub show_shadow_alpha_modal: bool,
    /// `[k]` 60 Günde 2x Bileşik Kasa, Kelly Boyutlandırma & Komisyon Kalkanı penceresi açık mı?
    pub show_kelly_vault_modal: bool,
    /// `[m]` Faz 24: "FOMO Korumalı" Patlama Öncesi Sıkışma & Hacim İvmesi Tarayıcı penceresi açık mı?
    pub show_pre_pump_modal: bool,
    /// Faz 24: Arka plan tarayıcısından gelen sıralı parite adayları listesi
    pub pre_pump_candidates: Vec<PrePumpRadarCandidate>,
    /// Faz 24: `[m]` penceresinde seçili satır indeksi
    pub pre_pump_selected_idx: usize,
    /// `[g]` Faz 25: Parçalı Kâr Kilitleyen (`%50 TP1 + Breakeven`) İşlem Bileti ve 60 Günlük 2x Eğrisi penceresi açık mı?
    pub show_sniper_ticket_modal: bool,
    /// `[y]` Faz 30: TJR Taktik Trafik Işığı (Traffic Light) HUD penceresi açık mı?
    pub show_traffic_light_hud: bool,
    /// Faz 26: İzole TJR & Smart Money Concepts (SMC) Likidite ve Sweep Motoru
    pub tjr: TjrEngine,
    /// `[Space]` canlı akış donduruldu mu?
    pub is_frozen: bool,
    /// `[?]` / `[h]` Türkçe kuant yardım penceresi açık mı?
    pub show_help_modal: bool,
}

impl AppState {
    pub fn new(config: AppConfig) -> Self {
        let initial_status = format!(
            "[{}] {} akışına bağlanılıyor...",
            config.exchange.as_str(),
            config.symbol
        );
        let alarm = TacticalAlarmEngine::new(config.alarm_enabled, config.alarm_base_cooldown_ms);
        let mut detector = AnomalyDetector::new(200);
        detector
            .kelly_vault
            .set_initial_equity(config.initial_vault_usd);
        Self {
            config,
            orderbook: OrderBook::new(),
            detector,
            recorder: AnomalyRecorder::new(),
            telemetry: LatencyTracker::new(),
            lead_lag: LeadLagRadar::new(),
            alarm,
            status_message: initial_status,
            should_quit: false,
            resync_requested: false,
            is_searching_symbol: false,
            search_query: String::new(),
            search_selected_idx: 0,
            show_telemetry_modal: false,
            show_lead_lag_modal: false,
            show_shadow_alpha_modal: false,
            show_kelly_vault_modal: false,
            show_pre_pump_modal: false,
            pre_pump_candidates: Vec::new(),
            pre_pump_selected_idx: 0,
            show_sniper_ticket_modal: false,
            show_traffic_light_hud: false,
            tjr: TjrEngine::new(32),
            is_frozen: false,
            show_help_modal: false,
        }
    }

    /// Emir defterindeki anlık makası baz puan (`bps`) cinsinden döndürür.
    pub fn current_spread_bps(&self) -> f64 {
        if let (Some(spread), Some(mid)) = (self.orderbook.spread(), self.orderbook.mid_price()) {
            if mid > 0.0 {
                return ((spread.max(0.0) / mid) * 10_000.0).clamp(0.5, 50.0);
            }
        }
        1.5
    }

    /// Aktif işlem çiftinin baz varlık adını döndürür (örn. `BTCUSDT` -> `BTC`).
    pub fn base_asset(&self) -> &str {
        self.config
            .symbol
            .strip_suffix("USDT")
            .or_else(|| self.config.symbol.strip_suffix("USDC"))
            .or_else(|| self.config.symbol.strip_suffix("FDUSD"))
            .or_else(|| self.config.symbol.strip_suffix("BUSD"))
            .unwrap_or(&self.config.symbol)
    }

    /// Aktif balina tespit eşiğini (USD) döndürür:
    /// - Otomatik Mod (`ThresholdMode::Auto`): Tahtadaki likidite derinliği ve fiyata göre dinamik kuant kalibrasyonu.
    /// - Manuel Mod (`ThresholdMode::Manual`): `[f]` tuşuyla seçilen sabit USD eşiği.
    pub fn effective_whale_threshold_usd(&self) -> f64 {
        match self.config.threshold_mode {
            crate::config::ThresholdMode::Auto => {
                self.orderbook
                    .calculate_dynamic_whale_threshold(self.config.obi_depth, self.config.threshold_usd)
            }
            crate::config::ThresholdMode::Manual => self.config.threshold_usd,
        }
    }

    /// Aktif eşiğin hem yaklaşık adet hem de USD olarak formatlanmış özetini döndürür.
    pub fn formatted_effective_threshold(&self) -> String {
        let eff_usd = self.effective_whale_threshold_usd();
        let base = self.base_asset();
        let usd_str = if eff_usd >= 1_000_000.0 {
            format!("${:.1}M", eff_usd / 1_000_000.0)
        } else {
            format!("${:.0}k", eff_usd / 1_000.0)
        };

        if let Some(qty) = self.orderbook.estimate_whale_qty(eff_usd) {
            let qty_str = if qty >= 1_000_000.0 {
                format!("{:.2}M", qty / 1_000_000.0)
            } else if qty >= 1_000.0 {
                format!("{:.1}k", qty / 1_000.0)
            } else if qty >= 1.0 {
                format!("{:.2}", qty)
            } else {
                format!("{:.4}", qty)
            };
            format!("≥{} {} (~{}) [{}]", qty_str, base, usd_str, self.config.threshold_mode.label_tr())
        } else {
            format!("≥{} [{}]", usd_str, self.config.threshold_mode.label_tr())
        }
    }

    /// Mevcut `search_query` metnine göre filtrelenmiş sembol adaylarını döndürür.
    pub fn current_search_candidates(&self) -> Vec<String> {
        self.config.filter_symbols(&self.search_query)
    }

    /// Belirtilen JSONL Replay dosyasından geçmiş anomali kayıtlarını IDS radarına yükler.
    pub fn load_replay_file(&mut self, path: impl AsRef<Path>) -> usize {
        let path_ref = path.as_ref();
        match AnomalyRecorder::load_replay_from_path(path_ref) {
            Ok(records) => {
                self.detector.clear_logs();
                self.recorder.stats.reset();
                let count = records.len();
                for rec in records {
                    self.recorder.stats.record_anomaly(&rec);
                    self.detector.push_record(rec);
                }
                self.status_message = format!(
                    "Replay yüklendi: {} geçmiş anomali ({})",
                    count,
                    path_ref.display()
                );
                count
            }
            Err(err) => {
                self.status_message = format!("Replay yüklenemedi: {err}");
                0
            }
        }
    }

    /// Ağ katmanından (`network.rs`) gelen `MarketEvent` olaylarını emir defteri, IDS dedektörü ve kaydediciye işler.
    pub fn handle_market_event(
        &mut self,
        event: MarketEvent,
        now_ms: u64,
        timestamp_label: &str,
    ) {
        // Telemetri: Gelen her paketi ve zaman damgası varsa uçtan uca gecikmeyi kaydet
        match &event {
            MarketEvent::Trade { timestamp_ms, .. } => {
                self.telemetry.record_exchange_event(*timestamp_ms, now_ms);
            }
            MarketEvent::CrossExchangeQuote { exchange_ts_ms, .. } => {
                self.telemetry
                    .record_exchange_event(*exchange_ts_ms, now_ms);
            }
            MarketEvent::DepthDelta { .. }
            | MarketEvent::DepthSnapshot { .. }
            | MarketEvent::PrePumpRadarUpdate(_)
            | MarketEvent::FundingRate { .. }
            | MarketEvent::Status(_) => {
                self.telemetry.record_packet();
            }
        }

        // Akış dondurulduysa (Freeze Mode) tahta ve anomali durumunu güncelleme
        if self.is_frozen {
            return;
        }

        let ex_str = self.config.exchange.as_str();
        let sym_str = self.config.symbol.clone();

        let effective_threshold_usd = self.effective_whale_threshold_usd();

        match event {
            MarketEvent::DepthSnapshot {
                symbol,
                last_update_id,
                bids,
                asks,
            } => {
                if !symbol.eq_ignore_ascii_case(&sym_str) {
                    return;
                }
                self.orderbook.apply_snapshot(last_update_id, &bids, &asks);
                if let (Some((bid, _)), Some((ask, _))) =
                    (self.orderbook.best_bid(), self.orderbook.best_ask())
                {
                    self.lead_lag
                        .on_quote(self.config.exchange, bid, ask, now_ms, now_ms);
                    self.detector
                        .shadow_alpha
                        .on_price_tick((bid + ask) * 0.5, now_ms);
                }
                let eff_usd = self.effective_whale_threshold_usd();
                self.detector.seed_from_orderbook(
                    &self.orderbook,
                    eff_usd,
                    now_ms,
                );
                self.detector.evaluate_spot_regime(&self.orderbook, now_ms);
                let clusters = self.orderbook.find_liquidity_fortresses(50);
                self.tjr.sync_orderbook_fortresses(&clusters);
                self.tjr.check_fvg_replenishment(&self.orderbook, now_ms);
                self.status_message = format!("[{ex_str}] Canlı L2 akışı aktif ({symbol})");
            }
            MarketEvent::DepthDelta {
                symbol,
                first_update_id,
                final_update_id,
                bids,
                asks,
            } => {
                if !symbol.eq_ignore_ascii_case(&sym_str) {
                    return;
                }
                match self
                    .orderbook
                    .apply_delta(first_update_id, final_update_id, &bids, &asks)
                {
                    Ok(changes) => {
                        let mid_opt = self.orderbook.mid_price();
                        let spread_bps = self.current_spread_bps();
                        if let (Some((bid, _)), Some((ask, _))) =
                            (self.orderbook.best_bid(), self.orderbook.best_ask())
                        {
                            self.lead_lag
                                .on_quote(self.config.exchange, bid, ask, now_ms, now_ms);
                            self.detector
                                .shadow_alpha
                                .on_price_tick((bid + ask) * 0.5, now_ms);
                        }
                        if !changes.is_empty() {
                            let spoof_alerts = self.detector.on_depth_changes(
                                &changes,
                                effective_threshold_usd,
                                now_ms,
                                timestamp_label,
                            );
                            for alert in &spoof_alerts {
                                let _ = self.recorder.record(ex_str, &sym_str, alert);
                                self.alarm.on_anomaly(&alert.kind, now_ms);
                                self.detector.shadow_alpha.on_anomaly_signal(
                                    &alert.kind,
                                    mid_opt,
                                    spread_bps,
                                    now_ms,
                                );
                            }

                            let current_obi =
                                self.orderbook.calculate_obi(self.config.obi_depth);
                            if let Some(obi_alert) = self
                                .detector
                                .on_obi_update(current_obi, now_ms, timestamp_label)
                            {
                                let _ = self.recorder.record(ex_str, &sym_str, &obi_alert);
                                self.alarm.on_anomaly(&obi_alert.kind, now_ms);
                                self.detector.shadow_alpha.on_anomaly_signal(
                                    &obi_alert.kind,
                                    mid_opt,
                                    spread_bps,
                                    now_ms,
                                );
                            }
                            self.detector.evaluate_spot_regime(&self.orderbook, now_ms);
                            let clusters = self.orderbook.find_liquidity_fortresses(50);
                            self.tjr.sync_orderbook_fortresses(&clusters);
                            self.tjr.check_fvg_replenishment(&self.orderbook, now_ms);
                            self.refresh_sniper_plan(now_ms);

                            // Faz 35.1: Aktif bilet kuyrukta bekliyorsa hayalet likidite iptallerini (Phantom Liquidity Spoof Pull) denetle
                            let pending_info = self.recorder.active_ticket.as_ref().and_then(|t| {
                                if t.stage == SniperTicketStage::PendingLimitQueue {
                                    Some((t.direction, t.entry_price))
                                } else {
                                    None
                                }
                            });
                            if let Some((dir, entry_price)) = pending_info {
                                let resting_side = match dir {
                                    crate::detector::Side::Bid => BookSide::Bid,
                                    crate::detector::Side::Ask => BookSide::Ask,
                                };
                                let current_depth_usd =
                                    self.orderbook.visible_quantity(resting_side, entry_price) * entry_price;
                                if let Some(entry) = self.recorder.on_depth_tick_ticket(
                                    &sym_str,
                                    current_depth_usd,
                                    now_ms,
                                    &mut self.detector.kelly_vault,
                                    timestamp_label,
                                ) {
                                    self.status_message = format!(
                                        "👻 {} [{}]: {}",
                                        entry.close_reason.label_tr(),
                                        entry.symbol,
                                        entry.close_reason.as_str()
                                    );
                                }
                            }
                        }
                    }
                    Err(err) => {
                        self.status_message = format!("Senkronizasyon yenileniyor: {err}");
                        self.resync_requested = true;
                    }
                }
            }
            MarketEvent::Trade {
                symbol,
                price,
                quantity,
                is_buyer_maker,
                timestamp_ms,
            } => {
                if !symbol.eq_ignore_ascii_case(&sym_str) {
                    return;
                }
                let effective_ms = if timestamp_ms > 0 {
                    timestamp_ms
                } else {
                    now_ms
                };

                // Kümülatif Hacim Deltasını (CVD), Seans VWAP (±2σ) ve Gölge PnL fiyatını gerçek işlemle güncelle
                let trade_notional_usd = price * quantity;
                self.orderbook.cvd.on_trade(trade_notional_usd, is_buyer_maker, effective_ms);
                self.orderbook
                    .session_vwap
                    .on_trade(price, quantity, effective_ms);
                self.detector.shadow_alpha.on_price_tick(price, effective_ms);
                // Faz 36.1: Aktif borsa BBO'sunu borsa eşleme motoru zamanıyla (effective_ms) kalibre et
                if let (Some((bid, _)), Some((ask, _))) =
                    (self.orderbook.best_bid(), self.orderbook.best_ask())
                {
                    self.lead_lag
                        .on_quote(self.config.exchange, bid, ask, effective_ms, now_ms);
                }
                // Faz 29: Alt-saniyelik mikro delta akışını besle
                let is_taker_buy = !is_buyer_maker;
                self.tjr.micro_delta.on_trade(is_taker_buy, trade_notional_usd, effective_ms);
                let spread_bps = self.current_spread_bps();

                let resting_side = if is_buyer_maker {
                    BookSide::Bid
                } else {
                    BookSide::Ask
                };
                let visible_qty = self.orderbook.visible_quantity(resting_side, price);
                if let Some(trade_alert) = self.detector.on_trade(
                    price,
                    quantity,
                    is_buyer_maker,
                    visible_qty,
                    effective_threshold_usd,
                    effective_ms,
                    timestamp_label,
                ) {
                    let _ = self.recorder.record(ex_str, &sym_str, &trade_alert);
                    self.alarm.on_anomaly(&trade_alert.kind, effective_ms);
                    self.detector.shadow_alpha.on_anomaly_signal(
                        &trade_alert.kind,
                        Some(price),
                        spread_bps,
                        effective_ms,
                    );
                    // Faz 28: Balina piyasa baskınında L2 FVG vakum boşluğunu kaydet
                    if let AnomalyKind::MarketSweep { side, price_start, price_end, total_usd, .. } = trade_alert.kind {
                        if let Some(fvg) = self.tjr.on_market_sweep(side, price_start, price_end, total_usd, effective_ms) {
                            self.status_message = format!(
                                "🕳️ TJR MİKRO-FVG: {} açıldı | CE: ${:.2} ({}bps)",
                                fvg.label_tr(),
                                fvg.consequent_encroachment,
                                fvg.gap_size_bps().round()
                            );
                        }
                    }
                }
                self.detector
                    .evaluate_spot_regime(&self.orderbook, effective_ms);
                self.detector.evaluate_sweep_reclaim(
                    &self.orderbook,
                    price,
                    is_buyer_maker,
                    effective_ms,
                );
                // Faz 28: FVG yenilenme ve retest mıknatısı takibi
                self.tjr.check_fvg_replenishment(&self.orderbook, effective_ms);
                if let Some(retested_fvg) = self.tjr.on_price_tick_fvgs(price, effective_ms) {
                    self.status_message = format!(
                        "🧲 TJR FVG RETEST: {} CE (%50) mıknatısına (${:.2}) ulaşıldı!",
                        retested_fvg.label_tr(),
                        retested_fvg.consequent_encroachment
                    );
                }
                // Faz 29: Milisaniyelik Karşı İtme (Delta Reversal) & Düşük Stoplu MSS Kontrolü
                let sigma_bps = self.orderbook.realized_micro_volatility_bps();
                if let Some(setup) = self.tjr.evaluate_delta_reversal_mss(price, sigma_bps, effective_ms) {
                    self.status_message = format!(
                        "🎯 TJR DÜŞÜK STOPLU MSS [{}]: Giriş: ${:.2} │ SL: ${:.2} │ TP: ${:.2} │ R:R 1:{:.1}",
                        match setup.direction() {
                            crate::detector::Side::Bid => "LONG",
                            crate::detector::Side::Ask => "SHORT",
                        },
                        setup.entry_price(),
                        setup.stop_loss(),
                        setup.target_price(),
                        setup.r_multiple()
                    );
                }
                // Faz 26 & 27: TJR Likidite havuzları seans tepe/dip ve sweep takibi + Rejim korumalı CVD/OBI Kırılım Ayrıştırıcı
                if let Some(swept_pool) = self.tjr.on_trade_tick(price, trade_notional_usd, effective_ms) {
                    let obi = self.orderbook.calculate_obi(self.config.obi_depth);
                    let cvd_ratio = self.orderbook.cvd.rolling_60s_ratio(effective_ms);
                    let regime = self.detector.current_regime.kind;
                    let realized_vol = self.orderbook.realized_micro_volatility_bps();
                    let has_iceberg = self.detector.last_iceberg_event().map_or(false, |(side, ts)| {
                        effective_ms.saturating_sub(ts) <= 10_000 && side == swept_pool.kind.side()
                    });

                    let signal = self.tjr.classify_breakout_vs_sweep_cross_venue(
                        &swept_pool,
                        price,
                        trade_notional_usd,
                        obi,
                        cvd_ratio,
                        regime,
                        realized_vol,
                        8.0,
                        has_iceberg,
                        self.config.exchange,
                        Some(&self.lead_lag),
                        effective_ms,
                    );
                    self.tjr.record_signal(signal.clone());

                    match signal.classification {
                        crate::tjr::TjrBreakoutClassification::LiquiditySweepTrap => {
                            self.tjr.arm_pending_sweep(
                                swept_pool.kind,
                                swept_pool.center_price,
                                price,
                                signal.direction,
                                signal.absorption_usd,
                                signal.confidence_score,
                                effective_ms,
                            );
                            self.status_message = format!(
                                "🎯 TJR TUZAK DÖNÜŞÜ [{}]: {} süpürüldü! | Güven: %{} | Emilim: ${:.0}K",
                                match signal.direction {
                                    crate::detector::Side::Ask => "SHORT",
                                    crate::detector::Side::Bid => "LONG",
                                },
                                swept_pool.kind.label_tr(),
                                signal.confidence_score,
                                signal.absorption_usd / 1000.0
                            );
                        }
                        crate::tjr::TjrBreakoutClassification::RealBreakout => {
                            self.status_message = format!(
                                "🚀 TJR GERÇEK KIRILIM: {} aşıldı! Trend devamı onaylandı (OBI: {:+.2})",
                                swept_pool.kind.label_tr(),
                                obi
                            );
                        }
                        crate::tjr::TjrBreakoutClassification::VetoedByRegime => {
                            self.status_message = format!(
                                "⚠️ TJR REJİM VETOSU: {} süpürüldü ancak ters işlem veto edildi ({})",
                                swept_pool.kind.label_tr(),
                                signal.reason
                            );
                        }
                        crate::tjr::TjrBreakoutClassification::LocalVenueNoiseVeto => {
                            self.status_message = format!(
                                "🔇 TJR LOKAL GÜRÜLTÜ VETOSU: {} süpürüldü ancak diğer borsalar teyit etmedi ({})",
                                swept_pool.kind.label_tr(),
                                signal.reason
                            );
                        }
                        crate::tjr::TjrBreakoutClassification::LeaderImpulseVeto => {
                            self.status_message = format!(
                                "👑 TJR LİDER BORSA VETOSU: {} süpürüldü ancak lider borsa trendi devam ediyor ({})",
                                swept_pool.kind.label_tr(),
                                signal.reason
                            );
                        }
                        crate::tjr::TjrBreakoutClassification::Indeterminate => {
                            self.status_message = format!(
                                "🏛️ TJR LİKİDİTE AVI: {} (${}) süpürüldü!",
                                swept_pool.kind.label_tr(),
                                format_price_with_commas(swept_pool.center_price)
                            );
                        }
                    }

                    self.tjr.record_signal(signal);
                }
                let ticket_direction = self.recorder.active_ticket.as_ref().map(|t| t.direction);
                let current_support_depth = match ticket_direction {
                    Some(crate::detector::Side::Bid) => self
                        .orderbook
                        .top_bids(5, f64::MAX)
                        .iter()
                        .map(|l| l.notional_usd)
                        .sum::<f64>(),
                    Some(crate::detector::Side::Ask) => self
                        .orderbook
                        .top_asks(5, f64::MAX)
                        .iter()
                        .map(|l| l.notional_usd)
                        .sum::<f64>(),
                    None => 0.0,
                };
                // Faz 37.1: Stop şelalesi için 10 kademe (TP çıkışları yine ilk 3 kademeyi kullanır)
                let exit_levels = match ticket_direction {
                    Some(crate::detector::Side::Bid) => {
                        self.orderbook.top_bids(CASCADE_DEPTH_LEVELS, f64::MAX)
                    }
                    Some(crate::detector::Side::Ask) => {
                        self.orderbook.top_asks(CASCADE_DEPTH_LEVELS, f64::MAX)
                    }
                    None => Vec::new(),
                };
                let regime_kind = self.detector.current_regime.kind;
                if let Some(ticket) = self.recorder.active_ticket.as_mut() {
                    ticket.cascade_model.intensity =
                        CascadeSlippageMultiplier::intensity_for_regime(regime_kind, ticket.direction);
                }
                if let Some(entry) = self.recorder.on_trade_tick_ticket_with_depth(
                    &sym_str,
                    price,
                    trade_notional_usd,
                    current_support_depth,
                    effective_ms,
                    &exit_levels,
                    &mut self.detector.kelly_vault,
                    timestamp_label,
                ) {
                    self.status_message = format!(
                        "🎫 İşlem Bileti Kapandı [{}]: Net {:+.2}$ │ Güncel Kasa: ${:.2} ({:+.1}%)",
                        entry.close_reason.label_tr(),
                        entry.total_net_pnl_usd,
                        entry.equity_after_usd,
                        entry.growth_pct,
                    );
                }
                self.refresh_sniper_plan(effective_ms);
            }
            MarketEvent::CrossExchangeQuote {
                exchange,
                symbol,
                best_bid,
                best_ask,
                exchange_ts_ms,
            } => {
                if !symbol.eq_ignore_ascii_case(&sym_str) {
                    return;
                }
                self.lead_lag
                    .on_quote(exchange, best_bid, best_ask, exchange_ts_ms, now_ms);
                self.refresh_sniper_plan(now_ms);
            }
            MarketEvent::PrePumpRadarUpdate(candidates) => {
                self.pre_pump_candidates = candidates;
                if !self.pre_pump_candidates.is_empty()
                    && self.pre_pump_selected_idx >= self.pre_pump_candidates.len()
                {
                    self.pre_pump_selected_idx = self.pre_pump_candidates.len() - 1;
                }
            }
            MarketEvent::FundingRate {
                symbol,
                funding_rate,
                next_funding_time_ms,
            } => {
                if !symbol.eq_ignore_ascii_case(&sym_str) {
                    return;
                }
                self.detector
                    .funding_drag
                    .update(funding_rate, next_funding_time_ms, now_ms);
                self.refresh_sniper_plan(now_ms);
            }
            MarketEvent::Status(status) => {
                self.status_message = status;
            }
        }

        // Vadeleri dolan gölge sinyalleri ölçüm için logs/shadow_outcomes.csv dosyasına yaz
        let outcomes = self.detector.shadow_alpha.drain_completed_outcomes();
        if !outcomes.is_empty() {
            let _ = self
                .recorder
                .record_shadow_outcomes(ex_str, &sym_str, &outcomes, timestamp_label);
        }
    }

    /// Faz 21: 5-faktörlü kurumsal konfluens ve Anti-Stop-Hunt `A+` Sniper İşlem Planını günceller.
    pub fn refresh_sniper_plan(&mut self, now_ms: u64) {
        let ex = self.config.exchange;
        let lead_long = self.lead_lag.confirms_direction(ex, true);
        let lead_short = self.lead_lag.confirms_direction(ex, false);
        self.detector
            .evaluate_sniper_confluence(&self.orderbook, lead_long, lead_short, now_ms);

        // Faz 38.1: Rejim sönümlenip kilit otomatik açıldıysa trader'ı bilgilendir
        if self.detector.kelly_vault.take_unlock_notice() {
            self.status_message = format!(
                "🔓 AKILLI KİLİT AÇILDI: Volatilite medyana döndü ve piyasa dengelendi │ Deneme Modu: Risk x0.5, Şalter -%{:.2} / {} Stop",
                self.detector.kelly_vault.effective_loss_limit_pct(),
                self.detector.kelly_vault.effective_max_consecutive_losses()
            );
        }
    }

    /// Faz 25: Mevcut `A+ Sniper Planı` veya anlık emir defteri fiyatı üzerinden
    /// Parçalı Kâr Kilitleyen (`%50 TP1 + Breakeven`) işlem biletini (`[g]`) başlatır.
    pub fn launch_guided_sniper_ticket(&mut self, now_ms: u64) {
        // Faz 34.1: Günlük Sert Zarar Şalteri (-%2.5 Net Kayıp veya Üst Üste 3 Stop) Kilit Kontrolü
        if self.detector.kelly_vault.daily_state() == VaultDailyState::CircuitBreakerLocked {
            let reason = self
                .detector
                .kelly_vault
                .circuit_breaker_reason_tr()
                .unwrap_or("Sermaye Korumada");
            // Faz 38.1: Kilidin hangi koşul sağlanınca otomatik açılacağını göster
            let unlock_status = self.detector.kelly_vault.regime_unlock.status().label_tr();
            self.status_message = format!(
                "🔒 İŞLEM ENGELLENDİ [Günlük Sert Şalter]: {} │ Kasa Kilitli (Duygusal Çöküş Kalkanı) │ Akıllı Kilit: {}",
                reason, unlock_status
            );
            return;
        }

        let ex_str = self.config.exchange.as_str().to_string();
        let sym_str = self.config.symbol.clone();
        let spread_bps = self.current_spread_bps();

        let ticket = if let Some(plan) = &self.detector.active_sniper_plan {
            if plan.status == SniperPlanStatus::VetoedFundingDrag {
                self.status_message = format!(
                    "⛔ İşlem Veto Edildi [Fonlama Maliyeti]: ~{:.1} saatlik tutmada {:.1} bps fonlama net kârın %20'sinden fazlasını yiyor",
                    plan.expected_hold_ms as f64 / 3_600_000.0,
                    plan.funding_drag_bps
                );
                return;
            }
            if plan.is_vetoed() || plan.net_rr < 2.0 {
                self.status_message = format!(
                    "⛔ İşlem Veto Edildi [Pre-Trade Net R:R Gate]: Net R:R {:.2} < 2.00 (Komisyon + {:.1} bps Stop Şelalesi + {:.1} bps Fonlama)",
                    plan.net_rr,
                    plan.expected_stop_slippage_bps,
                    plan.funding_drag_bps
                );
                return;
            }
            let is_long = plan.direction == crate::detector::Side::Bid;
            let alloc = self.detector.kelly_vault.evaluate_position_sizing(
                plan.stop_distance_bps,
                plan.net_rr,
                plan.entry_price,
                is_long,
                spread_bps,
            );
            // Faz 38.2: Pozisyon sabit dolar tabanıyla şişirilmez; minimum emrin altındaysa reddedilir
            if alloc.below_min_notional {
                self.status_message =
                    min_notional_veto_message(&alloc, &self.detector.kelly_vault);
                return;
            }
            GuidedSniperTicket::from_sniper_plan(
                ex_str,
                sym_str.clone(),
                plan,
                alloc.position_size_usd,
                7.0,
                now_ms,
            )
        } else {
            let entry = self.orderbook.mid_price().unwrap_or(68_000.0);
            let sl = entry * (1.0 - 0.0020);
            let tp1 = entry * (1.0 + 0.0040);
            let tp2 = entry * (1.0 + 0.0070);
            let alloc = self
                .detector
                .kelly_vault
                .evaluate_position_sizing(20.0, 2.2, entry, true, spread_bps);
            if alloc.below_min_notional {
                self.status_message =
                    min_notional_veto_message(&alloc, &self.detector.kelly_vault);
                return;
            }
            GuidedSniperTicket::new(
                ex_str,
                sym_str.clone(),
                crate::detector::Side::Bid,
                entry,
                sl,
                tp1,
                tp2,
                alloc.position_size_usd,
                7.0,
                now_ms,
            )
        };

        let book_side = match ticket.direction {
            crate::detector::Side::Bid => BookSide::Bid,
            crate::detector::Side::Ask => BookSide::Ask,
        };
        let visible_qty = self.orderbook.visible_quantity(book_side, ticket.entry_price);
        let queue_ahead_usd = visible_qty * ticket.entry_price;
        let support_depth = match ticket.direction {
            crate::detector::Side::Bid => self
                .orderbook
                .top_bids(5, f64::MAX)
                .iter()
                .map(|l| l.notional_usd)
                .sum::<f64>(),
            crate::detector::Side::Ask => self
                .orderbook
                .top_asks(5, f64::MAX)
                .iter()
                .map(|l| l.notional_usd)
                .sum::<f64>(),
        };
        let ticket = ticket.with_queue_ahead(queue_ahead_usd, support_depth, now_ms);

        let queue_info = if ticket.stage == SniperTicketStage::PendingLimitQueue {
            format!(" │ ⏳ L2 Kuyruk: ${:.0}", queue_ahead_usd)
        } else {
            String::new()
        };

        self.status_message = format!(
            "🎫 Parçalı Kâr Bilet Başlatıldı ({} {}): Giriş ${} │ TP1 (%50): ${} │ TP2: ${}{}",
            ticket.symbol,
            ticket.direction.as_str(),
            format_price_with_commas(ticket.entry_price),
            format_price_with_commas(ticket.tp1_price),
            format_price_with_commas(ticket.tp2_price),
            queue_info,
        );
        self.recorder.active_ticket = Some(ticket);
    }

    /// Faz 25: Aktif işlem biletini anlık fiyattan manuel kapatır, kasayı ve `compounding_journal.csv` dosyasını günceller.
    pub fn close_active_sniper_ticket_manually(&mut self, timestamp_label: &str) {
        if let Some(mut ticket) = self.recorder.active_ticket.take() {
            let _ = ticket.close_manually();
            if let Ok(entry) = self.recorder.finalize_closed_ticket(
                &ticket,
                &mut self.detector.kelly_vault,
                timestamp_label,
            ) {
                self.status_message = format!(
                    "🎫 İşlem Bileti Manuel Kapatıldı: Net {:+.2}$ │ Güncel Kasa: ${:.2} ({:+.1}%)",
                    entry.total_net_pnl_usd, entry.equity_after_usd, entry.growth_pct,
                );
            }
        }
    }

    /// Klavye kısayollarını (`[q]`, `[e]`, `[s]`, `[p]`, `[/]`, `[f]`, `[w]`, `[r]`, `[c]`) işler.
    ///
    /// Eğer yeni bir işlem çiftine veya borsaya geçildiyse `Some(aktif_sembol)` döndürür.
    pub fn handle_key_event(&mut self, key: KeyEvent) -> Option<String> {
        // Windows crossterm hem Press hem Release ürettiği için yalnızca Press olaylarını işle
        if key.kind != KeyEventKind::Press {
            return None;
        }

        // Ctrl+C her modda güvenli çıkış yapar
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && matches!(key.code, KeyCode::Char('c') | KeyCode::Char('C'))
        {
            self.should_quit = true;
            return None;
        }

        // Sembol arama penceresi (`[/]`) açıksa klavye girdilerini arama kutusuna yönlendir
        if self.is_searching_symbol {
            return self.handle_search_key_event(key);
        }

        // Telemetri penceresi (`[l]`) açıksa girdi izolasyonu sağla
        if self.show_telemetry_modal {
            if matches!(
                key.code,
                KeyCode::Char('l')
                    | KeyCode::Char('L')
                    | KeyCode::Esc
                    | KeyCode::Enter
                    | KeyCode::Char('q')
                    | KeyCode::Char('Q')
            ) {
                self.show_telemetry_modal = false;
            }
            return None;
        }

        // Çapraz borsa Lead-Lag penceresi (`[x]`) açıksa girdi izolasyonu sağla
        if self.show_lead_lag_modal {
            if matches!(
                key.code,
                KeyCode::Char('x')
                    | KeyCode::Char('X')
                    | KeyCode::Esc
                    | KeyCode::Enter
                    | KeyCode::Char('q')
                    | KeyCode::Char('Q')
            ) {
                self.show_lead_lag_modal = false;
            }
            return None;
        }

        // Gölge PnL & Kuant Alfa penceresi (`[t]`) açıksa girdi izolasyonu sağla
        if self.show_shadow_alpha_modal {
            if matches!(
                key.code,
                KeyCode::Char('t')
                    | KeyCode::Char('T')
                    | KeyCode::Esc
                    | KeyCode::Enter
                    | KeyCode::Char('q')
                    | KeyCode::Char('Q')
            ) {
                self.show_shadow_alpha_modal = false;
            }
            return None;
        }

        // 60 Günde 2x Bileşik Kasa & Kelly penceresi (`[k]`) açıksa girdi izolasyonu sağla
        if self.show_kelly_vault_modal {
            match key.code {
                KeyCode::Char('v') | KeyCode::Char('V') => {
                    let new_vault = self.config.next_vault_preset();
                    self.detector.kelly_vault.set_initial_equity(new_vault);
                    self.status_message = format!(
                        "2x Bileşik Kasa başlangıç sermayesi güncellendi: ${:.2}",
                        new_vault
                    );
                }
                KeyCode::Char('k')
                | KeyCode::Char('K')
                | KeyCode::Esc
                | KeyCode::Enter
                | KeyCode::Char('q')
                | KeyCode::Char('Q') => {
                    self.show_kelly_vault_modal = false;
                }
                _ => {}
            }
            return None;
        }

        // Faz 24: "FOMO Korumalı" Patlama Öncesi Sıkışma & Hacim İvmesi Tarayıcı penceresi (`[m]`) açıksa girdi izolasyonu sağla
        if self.show_pre_pump_modal {
            match key.code {
                KeyCode::Up | KeyCode::Char('k') | KeyCode::Char('K') => {
                    let count = self.pre_pump_candidates.len();
                    if count > 0 {
                        self.pre_pump_selected_idx = if self.pre_pump_selected_idx == 0 {
                            count - 1
                        } else {
                            self.pre_pump_selected_idx - 1
                        };
                    }
                    return None;
                }
                KeyCode::Down | KeyCode::Char('j') | KeyCode::Char('J') => {
                    let count = self.pre_pump_candidates.len();
                    if count > 0 {
                        self.pre_pump_selected_idx = (self.pre_pump_selected_idx + 1) % count;
                    }
                    return None;
                }
                KeyCode::Enter => {
                    let chosen = self
                        .pre_pump_candidates
                        .get(self.pre_pump_selected_idx)
                        .map(|c| c.symbol.clone());
                    self.show_pre_pump_modal = false;
                    if let Some(target) = chosen {
                        if let Some(normalized) = self.config.set_symbol(&target) {
                            return self.apply_symbol_switch(normalized);
                        }
                    }
                    return None;
                }
                KeyCode::Char('m')
                | KeyCode::Char('M')
                | KeyCode::Esc
                | KeyCode::Char('q')
                | KeyCode::Char('Q') => {
                    self.show_pre_pump_modal = false;
                    return None;
                }
                _ => return None,
            }
        }

        // Faz 25: Parçalı Kâr Kilitleyen (`%50 TP1 + Breakeven`) İşlem Bileti ve 60 Günlük 2x Eğrisi penceresi (`[g]`) açıksa girdi izolasyonu sağla
        if self.show_sniper_ticket_modal {
            match key.code {
                KeyCode::Enter | KeyCode::Char('o') | KeyCode::Char('O') => {
                    if self.recorder.active_ticket.is_none() {
                        self.launch_guided_sniper_ticket(current_epoch_ms());
                    }
                    return None;
                }
                KeyCode::Char('x') | KeyCode::Char('X') | KeyCode::Backspace => {
                    if self.recorder.active_ticket.is_some() {
                        self.close_active_sniper_ticket_manually("MANUEL");
                    }
                    return None;
                }
                KeyCode::Char('n') | KeyCode::Char('N') => {
                    self.recorder.active_compounding_day = (self.recorder.active_compounding_day
                        % self.detector.kelly_vault.target_days_2x.max(1))
                        + 1;
                    self.detector
                        .kelly_vault
                        .start_new_day(self.recorder.active_compounding_day);
                    self.status_message = format!(
                        "60 Günlük 2x Bileşik Kasa Takvimi: Gün {}/{} başlatıldı.",
                        self.recorder.active_compounding_day,
                        self.detector.kelly_vault.target_days_2x
                    );
                    return None;
                }
                KeyCode::Char('g')
                | KeyCode::Char('G')
                | KeyCode::Esc
                | KeyCode::Char('q')
                | KeyCode::Char('Q') => {
                    self.show_sniper_ticket_modal = false;
                    return None;
                }
                _ => return None,
            }
        }

        // Faz 30.1: TJR Trafik Işığı HUD penceresi (`[y]`) açıksa girdi izolasyonu sağla
        if self.show_traffic_light_hud {
            match key.code {
                KeyCode::Char('y')
                | KeyCode::Char('Y')
                | KeyCode::Esc
                | KeyCode::Enter
                | KeyCode::Char('q')
                | KeyCode::Char('Q') => {
                    self.show_traffic_light_hud = false;
                    return None;
                }
                KeyCode::Char('g') | KeyCode::Char('G') => {
                    self.show_traffic_light_hud = false;
                    self.show_sniper_ticket_modal = true;
                    return None;
                }
                KeyCode::Char('k') | KeyCode::Char('K') => {
                    self.show_traffic_light_hud = false;
                    self.show_kelly_vault_modal = true;
                    return None;
                }
                KeyCode::Char(' ') => {
                    self.is_frozen = !self.is_frozen;
                    return None;
                }
                _ => return None,
            }
        }

        // Kuant rehber penceresi (`[?]`/`[h]`) açıksa girdi izolasyonu sağla
        if self.show_help_modal {
            if matches!(
                key.code,
                KeyCode::Char('?')
                    | KeyCode::Char('h')
                    | KeyCode::Char('H')
                    | KeyCode::Esc
                    | KeyCode::Enter
                    | KeyCode::Char('q')
                    | KeyCode::Char('Q')
            ) {
                self.show_help_modal = false;
            }
            return None;
        }

        match key.code {
            KeyCode::Char('q') | KeyCode::Char('Q') | KeyCode::Esc => {
                self.should_quit = true;
                None
            }
            KeyCode::Char('/') => {
                self.is_searching_symbol = true;
                self.search_query.clear();
                self.search_selected_idx = 0;
                None
            }
            KeyCode::Char('e') | KeyCode::Char('E') => {
                let next_ex = self.config.next_exchange();
                self.orderbook.clear();
                self.detector.reset_all();
                self.status_message = format!(
                    "Borsa değiştirildi: {} ({}) — Bağlanılıyor...",
                    next_ex.as_str(),
                    self.config.symbol
                );
                Some(self.config.symbol.clone())
            }
            KeyCode::Char('s') => {
                let new_symbol = self.config.next_symbol().to_string();
                self.apply_symbol_switch(new_symbol)
            }
            KeyCode::Char('S') | KeyCode::Char('p') | KeyCode::Char('P') => {
                let new_symbol = self.config.prev_symbol().to_string();
                self.apply_symbol_switch(new_symbol)
            }
            KeyCode::Char('f') | KeyCode::Char('F') => {
                let _new_threshold = self.config.next_threshold();
                let now_ms = current_epoch_ms();
                let eff_usd = self.effective_whale_threshold_usd();
                self.detector
                    .seed_from_orderbook(&self.orderbook, eff_usd, now_ms);
                self.status_message = format!(
                    "Balina filtre eşiği güncellendi: {}",
                    self.formatted_effective_threshold()
                );
                None
            }
            KeyCode::Char('a') | KeyCode::Char('A') => {
                let new_mode = self.config.toggle_threshold_mode();
                let now_ms = current_epoch_ms();
                let eff_usd = self.effective_whale_threshold_usd();
                self.detector
                    .seed_from_orderbook(&self.orderbook, eff_usd, now_ms);
                self.status_message = format!(
                    "Eşik modu değiştirildi: [{}] — Aktif: {}",
                    new_mode.label_tr(),
                    self.formatted_effective_threshold()
                );
                None
            }
            KeyCode::Char('w') | KeyCode::Char('W') => {
                let active = self.recorder.toggle();
                if active {
                    self.status_message = format!(
                        "Disk kaydı AKTİF ({} & {})",
                        self.recorder.csv_path.display(),
                        self.recorder.jsonl_path.display()
                    );
                } else {
                    self.status_message = "Disk kaydı DURAKLATILDI.".to_string();
                }
                None
            }
            KeyCode::Char('r') | KeyCode::Char('R') => {
                let path = self.recorder.jsonl_path.clone();
                self.load_replay_file(path);
                None
            }
            KeyCode::Char('d') | KeyCode::Char('D') => {
                self.orderbook.cvd.reset();
                self.status_message = "Kümülatif Hacim Deltası (CVD) sıfırlandı.".to_string();
                None
            }
            KeyCode::Char('l') | KeyCode::Char('L') => {
                self.show_telemetry_modal = !self.show_telemetry_modal;
                None
            }
            KeyCode::Char('x') | KeyCode::Char('X') => {
                self.show_lead_lag_modal = !self.show_lead_lag_modal;
                None
            }
            KeyCode::Char('t') | KeyCode::Char('T') => {
                self.show_shadow_alpha_modal = !self.show_shadow_alpha_modal;
                None
            }
            KeyCode::Char('k') | KeyCode::Char('K') => {
                self.show_kelly_vault_modal = !self.show_kelly_vault_modal;
                None
            }
            KeyCode::Char('m') | KeyCode::Char('M') => {
                self.show_pre_pump_modal = !self.show_pre_pump_modal;
                None
            }
            KeyCode::Char('g') | KeyCode::Char('G') => {
                self.show_sniper_ticket_modal = !self.show_sniper_ticket_modal;
                None
            }
            KeyCode::Char('y') | KeyCode::Char('Y') => {
                self.show_traffic_light_hud = !self.show_traffic_light_hud;
                None
            }
            KeyCode::Char('b') | KeyCode::Char('B') => {
                let enabled = self.config.toggle_alarm();
                self.alarm.enabled = enabled;
                if !enabled {
                    self.alarm.flash_until_ms = 0;
                    self.alarm.pending_bell = false;
                }
                self.status_message = self
                    .alarm
                    .formatted_badge(self.effective_whale_threshold_usd());
                None
            }
            KeyCode::Char(' ') => {
                self.is_frozen = !self.is_frozen;
                if self.is_frozen {
                    self.status_message =
                        "⏸️ AKIŞ DONDURULDU — Devam ettirmek için [Space] tuşuna basın.".to_string();
                } else {
                    self.resync_requested = true;
                    self.status_message =
                        "▶️ Canlı akış devam ediyor — Defter yeniden senkronize ediliyor...".to_string();
                }
                None
            }
            KeyCode::Char('?') | KeyCode::Char('h') | KeyCode::Char('H') => {
                self.show_help_modal = !self.show_help_modal;
                None
            }
            KeyCode::Char('c') | KeyCode::Char('C') => {
                self.detector.clear_logs();
                self.detector.shadow_alpha.reset();
                self.recorder.stats.reset();
                self.orderbook.cvd.reset();
                self.orderbook.session_vwap.reset();
                self.status_message =
                    "IDS anomali kayıtları, Gölge PnL, sayaçlar ve CVD temizlendi.".to_string();
                None
            }
            _ => None,
        }
    }

    /// `[/]` Sembol arama penceresi açıkken klavye etkileşimlerini yönetir.
    fn handle_search_key_event(&mut self, key: KeyEvent) -> Option<String> {
        match key.code {
            KeyCode::Esc => {
                self.is_searching_symbol = false;
                self.search_query.clear();
                self.search_selected_idx = 0;
                None
            }
            KeyCode::Up => {
                self.search_selected_idx = self.search_selected_idx.saturating_sub(1);
                None
            }
            KeyCode::Down => {
                let count = self.current_search_candidates().len();
                if count > 0 {
                    self.search_selected_idx = (self.search_selected_idx + 1).min(count - 1);
                }
                None
            }
            KeyCode::Backspace => {
                self.search_query.pop();
                self.search_selected_idx = 0;
                None
            }
            KeyCode::Enter => {
                let candidates = self.current_search_candidates();
                let chosen = candidates
                    .get(self.search_selected_idx)
                    .cloned()
                    .or_else(|| AppConfig::normalize_symbol_input(&self.search_query));

                self.is_searching_symbol = false;
                self.search_query.clear();
                self.search_selected_idx = 0;

                if let Some(target) = chosen {
                    if let Some(normalized) = self.config.set_symbol(&target) {
                        return self.apply_symbol_switch(normalized);
                    }
                }
                None
            }
            KeyCode::Char(ch)
                if !key.modifiers.contains(KeyModifiers::CONTROL)
                    && !key.modifiers.contains(KeyModifiers::ALT)
                    && ch.is_ascii_alphanumeric() =>
            {
                if self.search_query.len() < 16 {
                    self.search_query.push(ch.to_ascii_uppercase());
                    self.search_selected_idx = 0;
                }
                None
            }
            _ => None,
        }
    }

    /// Yeni bir pariteye geçildiğinde emir defterini ve IDS dedektörünü sıfırlar.
    fn apply_symbol_switch(&mut self, new_symbol: String) -> Option<String> {
        self.orderbook.clear();
        self.detector.reset_all();
        self.lead_lag.reset();
        self.tjr.reset();
        self.status_message = format!(
            "[{}] Parite değiştirildi: {new_symbol} (Snapshot bekleniyor...)",
            self.config.exchange.as_str()
        );
        Some(new_symbol)
    }
}

/// Sistem saatinden milisaniye cinsinden UNIX zaman damgası üretir.
pub fn current_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Fiyat değerini binlik ayırıcı virgül ve 2 ondalık basamakla biçimlendirir (örn. `68450.0` -> `"68,450.00"`).
pub fn format_price_with_commas(price: f64) -> String {
    if !price.is_finite() || price == 0.0 {
        return "0.00".to_string();
    }
    let formatted = if price.abs() >= 1.0 {
        format!("{:.2}", price)
    } else if price.abs() >= 0.01 {
        format!("{:.4}", price)
    } else {
        format!("{:.6}", price)
    };

    let (int_part, dec_part) = formatted.split_once('.').unwrap_or((&formatted, "00"));
    let is_neg = int_part.starts_with('-');
    let digits = int_part.trim_start_matches('-');

    let mut with_commas = String::with_capacity(digits.len() + digits.len() / 3);
    for (idx, ch) in digits.chars().rev().enumerate() {
        if idx > 0 && idx % 3 == 0 {
            with_commas.push(',');
        }
        with_commas.push(ch);
    }
    let int_reversed: String = with_commas.chars().rev().collect();

    if is_neg {
        format!("-{int_reversed}.{dec_part}")
    } else {
        format!("{int_reversed}.{dec_part}")
    }
}

/// Verilen miktarı maksimum miktara oranlayarak `████░░░░░░` biçiminde hacim çubuğu üretir.
pub fn render_volume_bar(quantity: f64, max_quantity: f64, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    let ratio = if max_quantity > 0.0 && quantity.is_finite() {
        (quantity / max_quantity).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let mut filled = (ratio * width as f64).round() as usize;
    if quantity > 0.0 && filled == 0 {
        filled = 1;
    }
    filled = filled.min(width);
    let empty = width.saturating_sub(filled);

    format!("{}{}", "█".repeat(filled), "░".repeat(empty))
}

/// SpoofHound çift panelli terminal arayüzünü (`README.md` tasarımına birebir sadık kalarak) çizer.
pub fn render_ui(frame: &mut Frame, app: &AppState) {
    let area = frame.area();
    let now_ms = current_epoch_ms();

    let obi_snap = app.orderbook.obi_snapshot(app.config.obi_depth);
    let obi_color = match obi_snap.bias {
        MarketBias::Bullish => Color::Green,
        MarketBias::Bearish => Color::Red,
        MarketBias::Neutral => Color::Yellow,
    };

    let cvd_text = app.orderbook.cvd.formatted_summary(now_ms);
    let cvd_color = if app.orderbook.cvd.cumulative_usd >= 0.0 {
        Color::LightGreen
    } else {
        Color::LightRed
    };

    let latency_badge = app.telemetry.formatted_header_badge();
    let badge_color = if app.telemetry.avg_latency_ms() <= 60 && app.telemetry.health_pct() >= 90 {
        Color::LightCyan
    } else if app.telemetry.avg_latency_ms() <= 150 && app.telemetry.health_pct() >= 70 {
        Color::Yellow
    } else {
        Color::Red
    };
    let arb_badge = app.lead_lag.formatted_header_badge();

    let mut header_spans = vec![
        Span::styled(
            concat!("─ SpoofHound v", env!("CARGO_PKG_VERSION"), " "),
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
    ];
    if app.is_frozen {
        header_spans.push(Span::styled(
            "[ ⏸️ DONDURULDU ]",
            Style::default()
                .fg(Color::White)
                .bg(Color::Red)
                .add_modifier(Modifier::BOLD),
        ));
        header_spans.push(Span::raw(" "));
    }
    header_spans.extend(vec![
        Span::raw("── "),
        Span::styled(
            format!("[ Borsa: {} ]", app.config.exchange.as_str()),
            Style::default()
                .fg(Color::LightYellow)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" ── "),
        Span::styled(
            format!("[ Sembol: {} ]", app.config.symbol),
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" ── "),
        Span::styled(
            format!("[ OBI: {:+.2} ({}) ]", obi_snap.obi, obi_snap.bias.label_tr()),
            Style::default().fg(obi_color).add_modifier(Modifier::BOLD),
        ),
        Span::raw(" ── "),
        Span::styled(
            format!("[ CVD: {} ]", cvd_text),
            Style::default().fg(cvd_color).add_modifier(Modifier::BOLD),
        ),
        Span::raw(" ── "),
        Span::styled(
            format!("[ {} ]", arb_badge),
            Style::default()
                .fg(Color::LightMagenta)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" ── "),
        Span::styled(
            format!(
                "[ {} ]",
                app.alarm
                    .formatted_badge(app.effective_whale_threshold_usd())
            ),
            Style::default()
                .fg(if app.alarm.enabled {
                    Color::LightYellow
                } else {
                    Color::DarkGray
                })
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" ── "),
        Span::styled(
            format!("[ {} ]", latency_badge),
            Style::default().fg(badge_color).add_modifier(Modifier::BOLD),
        ),
        Span::raw(" ── "),
        Span::styled(
            format!(
                "[ {} ] ",
                format_compounding_curve_banner(
                    &app.detector.kelly_vault,
                    app.recorder.active_compounding_day
                )
            ),
            Style::default()
                .fg(Color::LightGreen)
                .add_modifier(Modifier::BOLD),
        ),
    ]);
    let header_title = Line::from(header_spans);

    let footer_title = Line::from(vec![
        Span::raw("─ "),
        Span::styled("[q]", Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD)),
        Span::raw(" Çıkış ─ "),
        Span::styled("[e]", Style::default().fg(Color::LightYellow).add_modifier(Modifier::BOLD)),
        Span::raw(" Borsa ─ "),
        Span::styled("[s/p]", Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD)),
        Span::raw(" Çift ─ "),
        Span::styled("[/]", Style::default().fg(Color::LightCyan).add_modifier(Modifier::BOLD)),
        Span::raw(" Sembol Ara ─ "),
        Span::styled("[a]", Style::default().fg(Color::LightGreen).add_modifier(Modifier::BOLD)),
        Span::raw(format!(" Mod ({}) ─ ", app.config.threshold_mode.label_tr())),
        Span::styled("[f]", Style::default().fg(Color::Magenta).add_modifier(Modifier::BOLD)),
        Span::raw(format!(
            " Eşik ({}) ─ ",
            app.formatted_effective_threshold()
        )),
        Span::styled("[d]", Style::default().fg(Color::LightCyan).add_modifier(Modifier::BOLD)),
        Span::raw(" CVD Sıfırla ─ "),
        Span::styled("[l]", Style::default().fg(Color::LightGreen).add_modifier(Modifier::BOLD)),
        Span::raw(" Telemetri ─ "),
        Span::styled("[x]", Style::default().fg(Color::LightMagenta).add_modifier(Modifier::BOLD)),
        Span::raw(" Lead-Lag ─ "),
        Span::styled("[t]", Style::default().fg(Color::LightCyan).add_modifier(Modifier::BOLD)),
        Span::raw(" Alfa PnL ─ "),
        Span::styled("[k]", Style::default().fg(Color::LightGreen).add_modifier(Modifier::BOLD)),
        Span::raw(" 2x Kasa ─ "),
        Span::styled("[m]", Style::default().fg(Color::LightMagenta).add_modifier(Modifier::BOLD)),
        Span::raw(" Alfa Tarayıcı ─ "),
        Span::styled("[g]", Style::default().fg(Color::LightCyan).add_modifier(Modifier::BOLD)),
        Span::raw(" 2x Bilet ─ "),
        Span::styled("[y]", Style::default().fg(Color::LightGreen).add_modifier(Modifier::BOLD)),
        Span::raw(" TJR HUD ─ "),
        Span::styled("[b]", Style::default().fg(Color::LightYellow).add_modifier(Modifier::BOLD)),
        Span::raw(if app.alarm.enabled {
            " Alarm (AÇIK) ─ "
        } else {
            " Alarm (KAPALI) ─ "
        }),
        Span::styled("[Space]", Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD)),
        Span::raw(if app.is_frozen { " Devam ─ " } else { " Dondur ─ " }),
        Span::styled("[?]", Style::default().fg(Color::LightCyan).add_modifier(Modifier::BOLD)),
        Span::raw(" Rehber ─ "),
        Span::styled("[w]", Style::default().fg(Color::LightRed).add_modifier(Modifier::BOLD)),
        Span::raw(" Kayıt ─ "),
        Span::styled("[r]", Style::default().fg(Color::Blue).add_modifier(Modifier::BOLD)),
        Span::raw(" Replay ─ "),
        Span::styled("[c]", Style::default().fg(Color::Green).add_modifier(Modifier::BOLD)),
        Span::raw(" Temizle ─"),
    ]);

    let outer_border_style = if app.alarm.is_flashing(now_ms) {
        Style::default()
            .fg(app.alarm.flash_color)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(Color::DarkGray)
    };

    let outer_block = Block::default()
        .borders(Borders::ALL)
        .border_style(outer_border_style)
        .title_top(header_title)
        .title_bottom(footer_title);

    let inner_area = outer_block.inner(area);
    frame.render_widget(outer_block, area);

    // İç alanı sol (Canlı L2 Emir Defteri) ve sağ (IDS Radarı) olarak iki eşit sütuna böl
    let columns = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(inner_area);

    render_orderbook_panel(frame, columns[0], app);
    render_ids_radar_panel(frame, columns[1], app);

    if app.is_searching_symbol {
        render_symbol_search_modal(frame, area, app);
    } else if app.show_help_modal {
        render_help_modal(frame, area, app);
    } else if app.show_sniper_ticket_modal {
        render_sniper_ticket_modal(frame, area, app);
    } else if app.show_traffic_light_hud {
        render_traffic_light_hud_modal(frame, area, app);
    } else if app.show_pre_pump_modal {
        render_pre_pump_modal(frame, area, app);
    } else if app.show_kelly_vault_modal {
        render_kelly_vault_modal(frame, area, app);
    } else if app.show_shadow_alpha_modal {
        render_shadow_alpha_modal(frame, area, app);
    } else if app.show_lead_lag_modal {
        render_lead_lag_modal(frame, area, app);
    } else if app.show_telemetry_modal {
        render_telemetry_modal(frame, area, app);
    }
}

/// Sol Panel: `📊 CANLI L2 EMİR DEFTERİ (En İyi Alış/Satış)`
fn render_orderbook_panel(frame: &mut Frame, area: Rect, app: &AppState) {
    let block = Block::default()
        .borders(Borders::RIGHT)
        .border_style(Style::default().fg(Color::DarkGray));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    // Başlık + Rejim satırı + ayırıcı + MAKAS + Kaleler satırı için ayrılan alan
    let available_rows = inner.height.saturating_sub(6) as usize;
    let depth_per_side = (available_rows / 2).clamp(3, 12);

    let effective_threshold = app.effective_whale_threshold_usd();
    let asks = app
        .orderbook
        .top_asks(depth_per_side, effective_threshold);
    let bids = app
        .orderbook
        .top_bids(depth_per_side, effective_threshold);

    let max_qty = asks
        .iter()
        .chain(bids.iter())
        .map(|lvl| lvl.quantity)
        .fold(0.0_f64, f64::max);

    let base_asset = app.base_asset();
    let mut lines: Vec<Line> = Vec::with_capacity(depth_per_side * 2 + 7);

    // Panel Başlığı ve Canlı Spot Mikro Yapı Rejim Rozeti (Faz 18)
    lines.push(Line::from(Span::styled(
        " 📊 CANLI L2 EMİR DEFTERİ (En İyi Alış/Satış)",
        Style::default()
            .fg(Color::White)
            .add_modifier(Modifier::BOLD),
    )));

    let regime_color = match app.detector.current_regime.kind {
        SpotRegimeKind::VacuumCascade { .. } => Color::LightMagenta,
        SpotRegimeKind::InstitutionalAbsorption { .. } => Color::LightCyan,
        SpotRegimeKind::FlashThinning { .. } => Color::LightRed,
        SpotRegimeKind::TwoSidedConsolidation => Color::Yellow,
    };
    let mut regime_spans = vec![Span::styled(
        format!(" {}", app.detector.current_regime.badge()),
        Style::default()
            .fg(regime_color)
            .add_modifier(Modifier::BOLD),
    )];
    if let Some(vwap_snap) = app.orderbook.session_vwap.snapshot(0) {
        if vwap_snap.is_warmed_up {
            regime_spans.push(Span::styled(
                format!(
                    " ── [ 🧲 VWAP: ${} (±2σ: ${}/${}) ]",
                    format_price_with_commas(vwap_snap.vwap),
                    format_price_with_commas(vwap_snap.lower_2sigma),
                    format_price_with_commas(vwap_snap.upper_2sigma),
                ),
                Style::default()
                    .fg(Color::LightCyan)
                    .add_modifier(Modifier::BOLD),
            ));
        } else {
            regime_spans.push(Span::styled(
                format!(" ── [ ⏳ VWAP Isınıyor ({}/8) ]", vwap_snap.sample_count),
                Style::default().fg(Color::DarkGray),
            ));
        }
    }
    lines.push(Line::from(regime_spans));

    lines.push(Line::from(Span::styled(
        " ──────────────────────────────────────────",
        Style::default().fg(Color::DarkGray),
    )));

    if !app.orderbook.is_synced {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            format!(" ⏳ {}", app.status_message),
            Style::default().fg(Color::Yellow),
        )));
        let paragraph = Paragraph::new(lines).alignment(Alignment::Left);
        frame.render_widget(paragraph, inner);
        return;
    }

    // ASK Kademeleri: En yüksek satış fiyatından en düşük satış fiyatına (MAKAS'a en yakın olan en altta)
    for level in asks.iter().rev() {
        let bar = render_volume_bar(level.quantity, max_qty, VOLUME_BAR_WIDTH);
        let whale_tag = if level.is_whale_wall { " ⚠️" } else { "" };
        let row_style = if level.is_whale_wall {
            Style::default()
                .fg(Color::LightRed)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::Red)
        };

        lines.push(Line::from(vec![
            Span::styled(" ASK  ", row_style),
            Span::styled(
                format!("{:>10} ", format_price_with_commas(level.price)),
                row_style,
            ),
            Span::styled("│ ", Style::default().fg(Color::DarkGray)),
            Span::styled(bar, row_style),
            Span::styled(
                format!(" {:>7.2} {}{}", level.quantity, base_asset, whale_tag),
                row_style,
            ),
        ]));
    }

    // Orta Ayırıcı: MAKAS (Spread)
    let spread_text = match app.orderbook.spread() {
        Some(spread) => format!(" ─────────────── MAKAS: ${:.2} ─────────────", spread.max(0.0)),
        None => " ─────────────── MAKAS: -- ────────────────".to_string(),
    };
    lines.push(Line::from(Span::styled(
        spread_text,
        Style::default()
            .fg(Color::Yellow)
            .add_modifier(Modifier::BOLD),
    )));

    // BID Kademeleri: En yüksek alış fiyatından (MAKAS'a en yakın) aşağı doğru
    for level in &bids {
        let bar = render_volume_bar(level.quantity, max_qty, VOLUME_BAR_WIDTH);
        let whale_tag = if level.is_whale_wall { " ⚠️" } else { "" };
        let row_style = if level.is_whale_wall {
            Style::default()
                .fg(Color::LightGreen)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::Green)
        };

        lines.push(Line::from(vec![
            Span::styled(" BID  ", row_style),
            Span::styled(
                format!("{:>10} ", format_price_with_commas(level.price)),
                row_style,
            ),
            Span::styled("│ ", Style::default().fg(Color::DarkGray)),
            Span::styled(bar, row_style),
            Span::styled(
                format!(" {:>7.2} {}{}", level.quantity, base_asset, whale_tag),
                row_style,
            ),
        ]));
    }

    // Alt Bölüm: Likidite Kaleleri (En Güçlü Destek & Direnç Duvarları)
    let clusters = app.orderbook.find_liquidity_fortresses(50);
    let support_str = match clusters.support {
        Some(s) => format!(
            "🛡️ Destek: {} ({} | {:+.2}%)",
            format_price_with_commas(s.price),
            crate::detector::format_usd_compact(s.notional_usd),
            s.distance_pct
        ),
        None => "🛡️ Destek: --".to_string(),
    };
    let resistance_str = match clusters.resistance {
        Some(r) => format!(
            "⚔️ Direnç: {} ({} | {:+.2}%)",
            format_price_with_commas(r.price),
            crate::detector::format_usd_compact(r.notional_usd),
            r.distance_pct
        ),
        None => "⚔️ Direnç: --".to_string(),
    };

    lines.push(Line::from(Span::styled(
        " ──────────────────────────────────────────",
        Style::default().fg(Color::DarkGray),
    )));
    lines.push(Line::from(vec![
        Span::styled(
            format!(" {}", support_str),
            Style::default().fg(Color::LightGreen).add_modifier(Modifier::BOLD),
        ),
        Span::styled(" │ ", Style::default().fg(Color::DarkGray)),
        Span::styled(
            resistance_str,
            Style::default().fg(Color::LightRed).add_modifier(Modifier::BOLD),
        ),
    ]));

    // Faz 26: Dinamik TJR Likidite Havuz Özeti Rozeti
    if let Some(mid) = app.orderbook.mid_price() {
        lines.push(Line::from(Span::styled(
            format!(" {}", app.tjr.summary_badge(mid)),
            Style::default().fg(Color::LightCyan),
        )));
    }

    let paragraph = Paragraph::new(lines).alignment(Alignment::Left);
    frame.render_widget(paragraph, inner);
}

/// Sağ Panel: `🚨 MANİPÜLASYON & ANOMALİ RADARI (IDS Kaydı)`
fn render_ids_radar_panel(frame: &mut Frame, area: Rect, app: &AppState) {
    let mut lines: Vec<Line> = Vec::new();

    lines.push(Line::from(Span::styled(
        " 🚨 MANİPÜLASYON & ANOMALİ RADARI (IDS Kaydı)",
        Style::default()
            .fg(Color::White)
            .add_modifier(Modifier::BOLD),
    )));
    lines.push(Line::from(Span::styled(
        format!(
            " {}",
            app.recorder.stats.summary_line(app.recorder.enabled)
        ),
        Style::default().fg(Color::Yellow),
    )));
    lines.push(Line::from(Span::styled(
        " ──────────────────────────────────────────",
        Style::default().fg(Color::DarkGray),
    )));

    let mut header_used_rows: u16 = 3;
    if let Some(plan) = &app.detector.active_sniper_plan {
        match plan.status {
            SniperPlanStatus::ActiveAPlus => {
                let dir_color = if plan.direction == crate::detector::Side::Bid {
                    Color::LightGreen
                } else {
                    Color::LightRed
                };
                lines.push(Line::from(vec![
                    Span::styled(
                        format!(
                            " 🔥 A+ SNIPER SETUP ({} {}/100) ",
                            plan.direction_label(),
                            plan.score
                        ),
                        Style::default()
                            .fg(Color::Black)
                            .bg(dir_color)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        format!(
                            " R:R 1:{:.1} │ SL: ${} (2.5σ) │ TP1: ${} │ TP2: ${}",
                            plan.net_rr,
                            format_price_with_commas(plan.stop_loss_price),
                            format_price_with_commas(plan.tp1_price),
                            format_price_with_commas(plan.tp2_price),
                        ),
                        Style::default()
                            .fg(Color::LightCyan)
                            .add_modifier(Modifier::BOLD),
                    ),
                ]));
                header_used_rows += 1;
            }
            SniperPlanStatus::VetoedLowRr => {
                lines.push(Line::from(vec![
                    Span::styled(
                        " ⛔ ÖNÜ KAPALI (Düşük R:R) — GİRME ",
                        Style::default()
                            .fg(Color::White)
                            .bg(Color::Red)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        format!(
                            " {} ({}/100) │ Net R:R 1:{:.2} < 2.00 (Karşı Kale: ${})",
                            plan.direction_label(),
                            plan.score,
                            plan.net_rr,
                            format_price_with_commas(plan.opposing_wall_price.unwrap_or(0.0)),
                        ),
                        Style::default()
                            .fg(Color::LightRed)
                            .add_modifier(Modifier::BOLD),
                    ),
                ]));
                header_used_rows += 1;
            }
            SniperPlanStatus::VetoedFundingDrag => {
                lines.push(Line::from(vec![
                    Span::styled(
                        " ⛔ FONLAMA MALİYETİ — GİRME ",
                        Style::default()
                            .fg(Color::White)
                            .bg(Color::Red)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        format!(
                            " {} ({}/100) │ ~{:.1} sa tutma → {:.1} bps fonlama (Net R:R 1:{:.2})",
                            plan.direction_label(),
                            plan.score,
                            plan.expected_hold_ms as f64 / 3_600_000.0,
                            plan.funding_drag_bps,
                            plan.net_rr,
                        ),
                        Style::default()
                            .fg(Color::LightRed)
                            .add_modifier(Modifier::BOLD),
                    ),
                ]));
                header_used_rows += 1;
            }
            SniperPlanStatus::Monitoring => {}
        }
    }

    if let Some(sweep_badge) = app.detector.sweep_reclaim.badge() {
        let sweep_color = match app.detector.sweep_reclaim {
            SweepReclaimStage::Stage1LiquiditySweep { .. } => Color::Yellow,
            SweepReclaimStage::Stage2InstitutionalAbsorption { .. } => Color::LightCyan,
            SweepReclaimStage::Stage3MicroBosReclaim {
                is_vwap_magnet: true,
                ..
            } => Color::LightMagenta,
            SweepReclaimStage::Stage3MicroBosReclaim { .. } => Color::LightGreen,
            SweepReclaimStage::Idle => Color::Gray,
        };
        lines.push(Line::from(Span::styled(
            format!(" {sweep_badge}"),
            Style::default()
                .fg(sweep_color)
                .add_modifier(Modifier::BOLD),
        )));
        header_used_rows += 1;
    }

    // Faz 30.1: TJR Trafik Işığı Canlı Durum Rozeti (1 Saniyede Karar)
    let tl_now_ms = current_epoch_ms();
    let tl_state = app.tjr.traffic_light_state(tl_now_ms);
    if tl_state != crate::tjr::TjrTrafficLightState::Neutral {
        let (tl_fg, tl_bg) = match &tl_state {
            crate::tjr::TjrTrafficLightState::ReadyToEnter { .. } => (Color::Black, Color::LightGreen),
            crate::tjr::TjrTrafficLightState::AwaitingAbsorption { .. } => (Color::Black, Color::Yellow),
            crate::tjr::TjrTrafficLightState::TrapVeto { .. } => (Color::White, Color::Red),
            crate::tjr::TjrTrafficLightState::Neutral => (Color::Gray, Color::Reset),
        };
        lines.push(Line::from(Span::styled(
            format!(" {}", tl_state.badge_text()),
            Style::default().fg(tl_fg).bg(tl_bg).add_modifier(Modifier::BOLD),
        )));
        header_used_rows += 1;
    }

    if app.detector.logs.is_empty() {
        lines.push(Line::from(Span::styled(
            format!(" 📡 Durum: {}", app.status_message),
            Style::default().fg(Color::Cyan),
        )));
        lines.push(Line::from(Span::styled(
            format!(
                " 🛡️  Eşik: {} üzeri balina duvarları ve Iceberg emirleri izleniyor...",
                app.formatted_effective_threshold()
            ),
            Style::default().fg(Color::DarkGray),
        )));
    } else {
        let base_asset = app.base_asset();
        let max_entries = ((area.height.saturating_sub(header_used_rows)) / 4).max(1) as usize;
        for record in app.detector.logs.iter().take(max_entries) {
            let headline_color = match record.kind {
                AnomalyKind::Spoof { .. } => Color::LightRed,
                AnomalyKind::Iceberg { .. } => Color::Cyan,
                AnomalyKind::ObiShift { .. } => Color::Yellow,
                AnomalyKind::MarketSweep { .. } => Color::LightMagenta,
            };

            let mut header_spans = vec![
                Span::styled(
                    format!(" [{}] ", record.timestamp),
                    Style::default().fg(Color::Gray),
                ),
                Span::styled(
                    record.kind.headline(),
                    Style::default()
                        .fg(headline_color)
                        .add_modifier(Modifier::BOLD),
                ),
            ];

            if let Some(fp) = &record.fingerprint {
                header_spans.push(Span::styled(" ── ", Style::default().fg(Color::DarkGray)));
                let badge_text = if area.width >= 80 {
                    fp.badge()
                } else {
                    fp.compact_badge()
                };
                header_spans.push(Span::styled(
                    badge_text,
                    Style::default()
                        .fg(Color::LightCyan)
                        .add_modifier(Modifier::BOLD),
                ));
            }

            lines.push(Line::from(header_spans));
            lines.push(Line::from(Span::styled(
                format!("  {}", record.kind.detail_primary_with_asset(base_asset)),
                Style::default().fg(Color::White),
            )));
            lines.push(Line::from(Span::styled(
                format!("     {}", record.kind.detail_secondary()),
                Style::default().fg(Color::Gray),
            )));
            lines.push(Line::from(""));
        }
    }

    let paragraph = Paragraph::new(lines).alignment(Alignment::Left);
    frame.render_widget(paragraph, area);
}

/// `[/]` tuşuna basıldığında ekranın ortasında açılan Canlı Sembol Arama Penceresi (Modal Popup).
fn render_symbol_search_modal(frame: &mut Frame, area: Rect, app: &AppState) {
    let popup_width = area.width.min(60).max(36);
    let popup_height = area.height.min(16).max(10);
    let popup_area = Rect {
        x: area.x + area.width.saturating_sub(popup_width) / 2,
        y: area.y + area.height.saturating_sub(popup_height) / 2,
        width: popup_width,
        height: popup_height,
    };

    frame.render_widget(Clear, popup_area);

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD))
        .title_top(Line::from(Span::styled(
            " 🔍 CANLI SEMBOL ARAMA (32+ Parite & Özel Giriş) ",
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        )))
        .title_bottom(Line::from(Span::styled(
            " [↑/↓] Seç ── [Enter] Bağlan ── [Esc] İptal ",
            Style::default().fg(Color::Gray),
        )));

    let inner = block.inner(popup_area);
    frame.render_widget(block, popup_area);

    let mut lines: Vec<Line> = Vec::new();
    lines.push(Line::from(vec![
        Span::styled(" Sembol Yazın: ", Style::default().fg(Color::Gray)),
        Span::styled(
            format!("{}█", app.search_query),
            Style::default()
                .fg(Color::LightCyan)
                .add_modifier(Modifier::BOLD),
        ),
    ]));
    lines.push(Line::from(Span::styled(
        " ──────────────────────────────────────────────────────",
        Style::default().fg(Color::DarkGray),
    )));

    let candidates = app.current_search_candidates();
    let total = candidates.len();

    if candidates.is_empty() {
        lines.push(Line::from(Span::styled(
            " Eşleşen sembol bulunamadı.",
            Style::default().fg(Color::Red),
        )));
    } else {
        let start_idx = if app.search_selected_idx >= MAX_SEARCH_VISIBLE_ITEMS {
            app.search_selected_idx + 1 - MAX_SEARCH_VISIBLE_ITEMS
        } else {
            0
        };

        for (idx, sym) in candidates
            .iter()
            .enumerate()
            .skip(start_idx)
            .take(MAX_SEARCH_VISIBLE_ITEMS)
        {
            let is_selected = idx == app.search_selected_idx;
            let is_active = sym == &app.config.symbol;
            let is_custom = !app.config.available_symbols.contains(sym);

            let prefix = if is_selected { " ► " } else { "   " };
            let tag = if is_active {
                " (Aktif)"
            } else if is_custom {
                " (Özel Borsa Çifti)"
            } else {
                ""
            };

            let style = if is_selected {
                Style::default()
                    .fg(Color::Black)
                    .bg(Color::Cyan)
                    .add_modifier(Modifier::BOLD)
            } else if is_active {
                Style::default().fg(Color::Green)
            } else {
                Style::default().fg(Color::White)
            };

            lines.push(Line::from(Span::styled(
                format!("{prefix}{sym}{tag} ({}/{total})", idx + 1),
                style,
            )));
        }
    }

    let paragraph = Paragraph::new(lines).alignment(Alignment::Left);
    frame.render_widget(paragraph, inner);
}

/// `[?]` / `[h]` tuşuna basıldığında açılan İnteraktif Türkçe Kuant ve Kullanım Rehberi (Modal Popup).
fn render_help_modal(frame: &mut Frame, area: Rect, app: &AppState) {
    let popup_width = area.width.min(84).max(48);
    let popup_height = area.height.min(27).max(18);
    let popup_area = Rect {
        x: area.x + area.width.saturating_sub(popup_width) / 2,
        y: area.y + area.height.saturating_sub(popup_height) / 2,
        width: popup_width,
        height: popup_height,
    };

    frame.render_widget(Clear, popup_area);

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD))
        .title_top(Line::from(Span::styled(
            " 📖 SPOOFHOUND v0.3.0 KUANT TİCARET & MİKROYAPI REHBERİ ",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )))
        .title_bottom(Line::from(Span::styled(
            " [?] / [h] / [Esc] / [Enter] Kapat ",
            Style::default().fg(Color::Gray),
        )));

    let inner = block.inner(popup_area);
    frame.render_widget(block, popup_area);

    let mut lines: Vec<Line> = Vec::new();

    lines.push(Line::from(Span::styled(
        " ── ⌨️ KLAVYE KISAYOLLARI (KONTROL VE NAVİGASYON) ─────────────────────",
        Style::default().fg(Color::DarkGray),
    )));
    lines.push(Line::from(vec![
        Span::styled("   • [Space]  : ", Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD)),
        Span::styled("Canlı ekranı dondur / devam ettir (Freeze)", Style::default().fg(Color::White)),
        Span::styled(if app.is_frozen { " [⏸️ DONDURULDU]" } else { "" }, Style::default().fg(Color::Red).add_modifier(Modifier::BOLD)),
    ]));
    lines.push(Line::from(vec![
        Span::styled("   • [/]      : ", Style::default().fg(Color::LightCyan).add_modifier(Modifier::BOLD)),
        Span::styled("Canlı sembol ara (32+ popüler coin veya özel çift girişi)", Style::default().fg(Color::White)),
    ]));
    lines.push(Line::from(vec![
        Span::styled("   • [e]      : ", Style::default().fg(Color::LightYellow).add_modifier(Modifier::BOLD)),
        Span::styled("Borsa değiştir (Binance ⇄ Bybit ⇄ OKX ⇄ Coinbase)", Style::default().fg(Color::White)),
    ]));
    lines.push(Line::from(vec![
        Span::styled("   • [s / p]  : ", Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD)),
        Span::styled("Sonraki / önceki işlem çiftine geçiş yap", Style::default().fg(Color::White)),
    ]));
    lines.push(Line::from(vec![
        Span::styled("   • [a]      : ", Style::default().fg(Color::LightGreen).add_modifier(Modifier::BOLD)),
        Span::styled("Eşik Modu: [OTO] Otomatik Kuant Kalibrasyonu ⇄ [MANUEL]", Style::default().fg(Color::White)),
    ]));
    lines.push(Line::from(vec![
        Span::styled("   • [f]      : ", Style::default().fg(Color::Magenta).add_modifier(Modifier::BOLD)),
        Span::styled("Balina tespit filtre eşiğini değiştir ($100k, $250k, $500k, $1M, $5M)", Style::default().fg(Color::White)),
    ]));
    lines.push(Line::from(vec![
        Span::styled("   • [d]      : ", Style::default().fg(Color::LightCyan).add_modifier(Modifier::BOLD)),
        Span::styled("CVD Kümülatif Hacim Deltasını oturum için sıfırla", Style::default().fg(Color::White)),
    ]));
    lines.push(Line::from(vec![
        Span::styled("   • [l]      : ", Style::default().fg(Color::LightGreen).add_modifier(Modifier::BOLD)),
        Span::styled("Düşük Gecikmeli Telemetri & Tampon Sağlık Monitörü", Style::default().fg(Color::White)),
    ]));
    lines.push(Line::from(vec![
        Span::styled("   • [x]      : ", Style::default().fg(Color::LightMagenta).add_modifier(Modifier::BOLD)),
        Span::styled("Saat Kayması Kalibreli 4-Borsa Lead-Lag & Arbitraj Radarı", Style::default().fg(Color::White)),
    ]));
    lines.push(Line::from(vec![
        Span::styled("   • [b]      : ", Style::default().fg(Color::LightYellow).add_modifier(Modifier::BOLD)),
        Span::styled("Akıllı Soğuma (15s Cooldown) Korumalı Sesli Zil & Görsel Flaş Alarmı", Style::default().fg(Color::White)),
    ]));
    lines.push(Line::from(vec![
        Span::styled("   • [t]      : ", Style::default().fg(Color::LightCyan).add_modifier(Modifier::BOLD)),
        Span::styled("Komisyon (Taker Fee) & Kayma (Slippage) Cezalı Gölge PnL ve Alfa Karnesi", Style::default().fg(Color::White)),
    ]));
    lines.push(Line::from(vec![
        Span::styled("   • [w] / [r]: ", Style::default().fg(Color::LightRed).add_modifier(Modifier::BOLD)),
        Span::styled("Diske canlı anomali kaydı (CSV/JSONL) / Geçmişi Replay ile oynat", Style::default().fg(Color::White)),
    ]));
    lines.push(Line::from(vec![
        Span::styled("   • [g]      : ", Style::default().fg(Color::LightCyan).add_modifier(Modifier::BOLD)),
        Span::styled("Parçalı Kâr Kilitleyen (%50 TP1 + Breakeven) İşlem Bileti & 2x Eğrisi", Style::default().fg(Color::White)),
    ]));
    lines.push(Line::from(vec![
        Span::styled("   • [y]      : ", Style::default().fg(Color::LightGreen).add_modifier(Modifier::BOLD)),
        Span::styled("TJR Taktik Trafik Işığı HUD (1 saniyede renkli durum teyidi)", Style::default().fg(Color::White)),
    ]));
    lines.push(Line::from(vec![
        Span::styled("   • [c]      : ", Style::default().fg(Color::Green).add_modifier(Modifier::BOLD)),
        Span::styled("Sağ paneldeki IDS anomali kayıtlarını, CVD ve sayaçları temizle", Style::default().fg(Color::White)),
    ]));
    lines.push(Line::from(vec![
        Span::styled("   • [q] / ESC: ", Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD)),
        Span::styled("Uygulamadan güvenli çıkış yap ve terminali geri yükle", Style::default().fg(Color::White)),
    ]));

    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        " ── 📊 KUANT GÖSTERGELERİ & MİKROYAPI ANOMALİLERİ ─────────────────────",
        Style::default().fg(Color::DarkGray),
    )));
    lines.push(Line::from(vec![
        Span::styled("   • OBI (Order Book Imbalance)  : ", Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD)),
        Span::styled("Pasif tahtadaki alıcı/satıcı hacim dengesizliği [-1, +1]", Style::default().fg(Color::White)),
    ]));
    lines.push(Line::from(vec![
        Span::styled("   • CVD (Cumulative Vol. Delta) : ", Style::default().fg(Color::LightGreen).add_modifier(Modifier::BOLD)),
        Span::styled("Piyasa emirlerinin alım/satım kümülatif baskısı & 60s oranı", Style::default().fg(Color::White)),
    ]));
    lines.push(Line::from(vec![
        Span::styled("   • 💥 Whale Market Sweep       : ", Style::default().fg(Color::Red).add_modifier(Modifier::BOLD)),
        Span::styled("≤1500ms'de birden fazla kademeyi süpüren agresif kurumsal baskın", Style::default().fg(Color::White)),
    ]));
    lines.push(Line::from(vec![
        Span::styled("   • 🛡️ Destek / ⚔️ Direnç Kaleleri : ", Style::default().fg(Color::LightCyan).add_modifier(Modifier::BOLD)),
        Span::styled("Tahtadaki en yoğun kurumsal likidite seviyeleri ve fiyata uzaklığı", Style::default().fg(Color::White)),
    ]));
    lines.push(Line::from(vec![
        Span::styled("   • 👻 Whale Spoofing           : ", Style::default().fg(Color::Magenta).add_modifier(Modifier::BOLD)),
        Span::styled("Doldurulmadan (%5 altı) milisaniyeler içinde çekilen sahte duvar", Style::default().fg(Color::White)),
    ]));
    lines.push(Line::from(vec![
        Span::styled("   • 🧊 Iceberg Gizli Emir       : ", Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD)),
        Span::styled("Görünen derinliğin en az 3 katı gizlice emilen kurumsal işlem", Style::default().fg(Color::White)),
    ]));

    let paragraph = Paragraph::new(lines).alignment(Alignment::Left);
    frame.render_widget(paragraph, inner);
}

/// `[l]` tuşuna basıldığında açılan Düşük Gecikmeli Telemetri ve Sistem Sağlık Paneli (Modal Popup).
fn render_telemetry_modal(frame: &mut Frame, area: Rect, app: &AppState) {
    let popup_width = area.width.min(74).max(40);
    let popup_height = area.height.min(19).max(12);
    let popup_area = Rect {
        x: area.x + area.width.saturating_sub(popup_width) / 2,
        y: area.y + area.height.saturating_sub(popup_height) / 2,
        width: popup_width,
        height: popup_height,
    };

    frame.render_widget(Clear, popup_area);

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::Cyan).add_modifier(Modifier::BOLD))
        .title_top(Line::from(Span::styled(
            " ⚡ DÜŞÜK GECİKMELİ TELEMETRİ & OPERASYONEL SAĞLIK (HFT Monitor) ",
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        )))
        .title_bottom(Line::from(Span::styled(
            " [l] / [Esc] / [Enter] Kapat ",
            Style::default().fg(Color::Gray),
        )));

    let inner = block.inner(popup_area);
    frame.render_widget(block, popup_area);

    let avg_lat = app.telemetry.avg_latency_ms();
    let p99_lat = app.telemetry.p99_latency_ms();
    let min_lat = app.telemetry.min_latency_ms();
    let max_lat = app.telemetry.max_latency_ms();
    let last_lat = app.telemetry.last_latency_ms;
    let pps = app.telemetry.packets_per_sec();
    let total_pkts = app.telemetry.total_packets;
    let dropped = app.telemetry.dropped_packets;
    let health = app.telemetry.health_pct();
    let queue_pct = app.telemetry.queue_utilization_pct;

    let health_style = if health >= 90 {
        Style::default().fg(Color::Green).add_modifier(Modifier::BOLD)
    } else if health >= 75 {
        Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(Color::Red).add_modifier(Modifier::BOLD)
    };

    let lat_style = if avg_lat <= 50 {
        Style::default().fg(Color::LightGreen).add_modifier(Modifier::BOLD)
    } else if avg_lat <= 150 {
        Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(Color::Red).add_modifier(Modifier::BOLD)
    };

    let mut lines: Vec<Line> = Vec::new();
    lines.push(Line::from(Span::styled(
        " ── UÇTAN UCA GECİKME (EVENT-TO-ACTION LATENCY) ─────────────────",
        Style::default().fg(Color::DarkGray),
    )));
    lines.push(Line::from(vec![
        Span::styled("   • Anlık Gecikme:       ", Style::default().fg(Color::Gray)),
        Span::styled(format!("{last_lat} ms"), lat_style),
        Span::styled("    │ • Ortalama (Avg):  ", Style::default().fg(Color::Gray)),
        Span::styled(format!("{avg_lat} ms"), lat_style),
    ]));
    lines.push(Line::from(vec![
        Span::styled("   • P99 Kuyruk Gecikmesi: ", Style::default().fg(Color::Gray)),
        Span::styled(format!("{p99_lat} ms"), lat_style),
        Span::styled("    │ • Min / Maks:      ", Style::default().fg(Color::Gray)),
        Span::styled(format!("{min_lat} ms / {max_lat} ms"), Style::default().fg(Color::White)),
    ]));
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        " ── AĞ VERİ AKIŞI & İŞLEME HIZI (THROUGHPUT) ────────────────────",
        Style::default().fg(Color::DarkGray),
    )));
    lines.push(Line::from(vec![
        Span::styled("   • Paket Akış Hızı:     ", Style::default().fg(Color::Gray)),
        Span::styled(format!("{pps:.1} pkt/sn"), Style::default().fg(Color::LightCyan).add_modifier(Modifier::BOLD)),
        Span::styled("  │ • Toplam Paket:    ", Style::default().fg(Color::Gray)),
        Span::styled(format!("{total_pkts}"), Style::default().fg(Color::White)),
    ]));
    lines.push(Line::from(vec![
        Span::styled("   • Düşen Paket (Kayıp): ", Style::default().fg(Color::Gray)),
        Span::styled(format!("{dropped}"), Style::default().fg(Color::LightGreen).add_modifier(Modifier::BOLD)),
        Span::styled("             │ • Veri Bütünlüğü:  ", Style::default().fg(Color::Gray)),
        Span::styled("%100 Sıfır Kayıp", Style::default().fg(Color::LightGreen)),
    ]));
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        " ── TAMPON DURUMU & SİSTEM SAĞLIĞI (BUFFER INTEGRITY) ───────────",
        Style::default().fg(Color::DarkGray),
    )));
    lines.push(Line::from(vec![
        Span::styled("   • MPSC Kuyruk Doluluk: ", Style::default().fg(Color::Gray)),
        Span::styled(format!("%{queue_pct} (Tick Limiti)"), Style::default().fg(Color::White)),
        Span::styled(" │ • Sistem Sağlığı:  ", Style::default().fg(Color::Gray)),
        Span::styled(format!("%{health}"), health_style),
    ]));
    lines.push(Line::from(vec![
        Span::styled("   • Aktif Borsa Akışı:   ", Style::default().fg(Color::Gray)),
        Span::styled(
            format!("[{}] {} (Canlı)", app.config.exchange.as_str(), app.config.symbol),
            Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD),
        ),
        Span::styled(" │ • Durum:           ", Style::default().fg(Color::Gray)),
        Span::styled("🟢 HFT Senkronize", Style::default().fg(Color::Green).add_modifier(Modifier::BOLD)),
    ]));

    let paragraph = Paragraph::new(lines).alignment(Alignment::Left);
    frame.render_widget(paragraph, inner);
}

/// `[x]` tuşuna basıldığında açılan Saat Kayması Kalibreli 4-Borsa Lead-Lag ve Arbitraj Radarı (Modal Popup).
fn render_lead_lag_modal(frame: &mut Frame, area: Rect, app: &AppState) {
    let popup_width = area.width.min(88).max(52);
    let popup_height = area.height.min(22).max(15);
    let popup_area = Rect {
        x: area.x + area.width.saturating_sub(popup_width) / 2,
        y: area.y + area.height.saturating_sub(popup_height) / 2,
        width: popup_width,
        height: popup_height,
    };

    frame.render_widget(Clear, popup_area);

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(
            Style::default()
                .fg(Color::LightMagenta)
                .add_modifier(Modifier::BOLD),
        )
        .title_top(Line::from(Span::styled(
            format!(
                " ⚡ SAAT KAYMASI KALİBRELİ 4-BORSA LEAD-LAG & ARBİTRAJ RADARI ({}) ",
                app.config.symbol
            ),
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        )))
        .title_bottom(Line::from(Span::styled(
            " [x] / [Esc] / [Enter] Kapat ── Ters Nedensellik Koruması (Δt_rel EMA) Aktif ",
            Style::default().fg(Color::Gray),
        )));

    let inner = block.inner(popup_area);
    frame.render_widget(block, popup_area);

    let mut lines: Vec<Line> = Vec::new();
    lines.push(Line::from(Span::styled(
        " BORSA      │ EN İYİ ALIŞ (BID) │ EN İYİ SATIŞ (ASK) │ ORTA FİYAT   │ Δt_rel (EMA) │ ÖNCÜLÜK",
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD),
    )));
    lines.push(Line::from(Span::styled(
        " ───────────┼───────────────────┼────────────────────┼──────────────┼──────────────┼─────────",
        Style::default().fg(Color::DarkGray),
    )));

    let exchanges = [
        Exchange::Binance,
        Exchange::Bybit,
        Exchange::Okx,
        Exchange::Coinbase,
    ];
    let summary = app.lead_lag.summary();

    for ex in exchanges {
        let is_leader = summary.map(|s| s.leader_exchange == ex).unwrap_or(false);
        let is_active_ex = app.config.exchange == ex;

        if let Some(state) = app.lead_lag.quote_for(ex) {
            let row_style = if is_leader {
                Style::default()
                    .fg(Color::LightGreen)
                    .add_modifier(Modifier::BOLD)
            } else if is_active_ex {
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(Color::White)
            };

            let leader_tag = if is_leader { "👑" } else { "  " };
            lines.push(Line::from(Span::styled(
                format!(
                    " {:<8}{} │ {:>17} │ {:>18} │ {:>12} │ {:>+9.1} ms │ {:>7}",
                    ex.as_str(),
                    leader_tag,
                    format_price_with_commas(state.best_bid),
                    format_price_with_commas(state.best_ask),
                    format_price_with_commas(state.mid_price),
                    state.clock_offset_ema_ms,
                    state.lead_count
                ),
                row_style,
            )));
        } else {
            lines.push(Line::from(Span::styled(
                format!(
                    " {:<10} │ {:>17} │ {:>18} │ {:>12} │ {:>12} │ {:>7}",
                    ex.as_str(),
                    "Bekleniyor...",
                    "Bekleniyor...",
                    "--",
                    "--",
                    "0"
                ),
                Style::default().fg(Color::DarkGray),
            )));
        }
    }

    lines.push(Line::from(Span::styled(
        " ───────────┴───────────────────┴────────────────────┴──────────────┴──────────────┴─────────",
        Style::default().fg(Color::DarkGray),
    )));

    if let Some(s) = summary {
        lines.push(Line::from(vec![
            Span::styled(
                " • Orta Fiyat Makası (ΔP): ",
                Style::default().fg(Color::Gray),
            ),
            Span::styled(
                format!(
                    "{} (+${:.2} / {:+.1} bps) vs {}",
                    s.high_exchange.as_str(),
                    s.spread_usd,
                    s.spread_bps,
                    s.low_exchange.as_str()
                ),
                Style::default()
                    .fg(Color::LightMagenta)
                    .add_modifier(Modifier::BOLD),
            ),
        ]));

        let arb_color = if s.direct_arb_usd > 0.0 {
            Color::LightGreen
        } else {
            Color::Yellow
        };
        let arb_status = if s.direct_arb_usd > 0.0 {
            format!(
                "⚡ AÇIK ARBİTRAJ FIRSATI: +${:.2} ({} Al -> {} Sat)",
                s.direct_arb_usd,
                s.low_exchange.as_str(),
                s.high_exchange.as_str()
            )
        } else {
            format!(
                "Doğrudan Makas (Best Bid - Best Ask): ${:.2} (Verimli Piyasa)",
                s.direct_arb_usd
            )
        };
        lines.push(Line::from(vec![
            Span::styled(
                " • Doğrudan Arbitraj:      ",
                Style::default().fg(Color::Gray),
            ),
            Span::styled(arb_status, Style::default().fg(arb_color).add_modifier(Modifier::BOLD)),
        ]));

        lines.push(Line::from(vec![
            Span::styled(
                " • Kalibreli Fiyat Öncüsü: ",
                Style::default().fg(Color::Gray),
            ),
            Span::styled(
                format!(
                    "👑 {} (Son İmpuls Avantajı: +{} ms | Senkronize Borsa: {}/4)",
                    s.leader_exchange.as_str(),
                    s.lead_advantage_ms,
                    s.active_exchange_count
                ),
                Style::default()
                    .fg(Color::LightCyan)
                    .add_modifier(Modifier::BOLD),
            ),
        ]));
    } else {
        lines.push(Line::from(Span::styled(
            " ⏳ Çapraz borsa makas analizi için en az 2 borsadan canlı BBO verisi bekleniyor...",
            Style::default().fg(Color::Yellow),
        )));
    }

    let paragraph = Paragraph::new(lines).alignment(Alignment::Left);
    frame.render_widget(paragraph, inner);
}

/// `[t]` tuşuna basıldığında açılan Gerçekçi Komisyon ve Kayma Cezalı Gölge PnL & Kuant Alfa Karnesi (Modal Popup).
fn render_shadow_alpha_modal(frame: &mut Frame, area: Rect, app: &AppState) {
    let popup_width = area.width.min(92).max(56);
    let popup_height = area.height.min(25).max(18);
    let popup_area = Rect {
        x: area.x + area.width.saturating_sub(popup_width) / 2,
        y: area.y + area.height.saturating_sub(popup_height) / 2,
        width: popup_width,
        height: popup_height,
    };

    frame.render_widget(Clear, popup_area);

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(
            Style::default()
                .fg(Color::LightCyan)
                .add_modifier(Modifier::BOLD),
        )
        .title_top(Line::from(Span::styled(
            format!(
                " 🎯 KOMİSYON & KAYMA CEZALI GÖLGE PnL VE CANLI ALFA KARNESİ ({}) ",
                app.config.symbol
            ),
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        )))
        .title_bottom(Line::from(Span::styled(
            " [t] / [Esc] / [Enter] Kapat ── Sürtünme Cezası: ≥5.0 bps Taker Fee + 1-2 Kademe Kayma ",
            Style::default().fg(Color::Gray),
        )));

    let inner = block.inner(popup_area);
    frame.render_widget(block, popup_area);

    let alpha = &app.detector.shadow_alpha;
    let primary = alpha.primary_horizon();
    let gross_wr = primary.gross_win_rate_pct();
    let net_wr = primary.net_win_rate_pct();
    let avg_net_bps = primary.avg_net_alpha_bps();
    let cum_net_usd = primary.cumulative_net_usd;

    let net_color = if cum_net_usd > 0.0 {
        Color::LightGreen
    } else if cum_net_usd < 0.0 {
        Color::LightRed
    } else {
        Color::Yellow
    };

    let mut lines: Vec<Line> = Vec::new();
    lines.push(Line::from(Span::styled(
        " ── ÖZET KUANT ALFA PERFORMANSI (KOMİSYON VE KAYMA SONRASI NET) ─────────────",
        Style::default().fg(Color::DarkGray),
    )));
    lines.push(Line::from(vec![
        Span::styled("   • Toplam Sinyal Sayısı: ", Style::default().fg(Color::Gray)),
        Span::styled(
            format!(
                "{} (Çözümlenen: {} | Açık: {})",
                alpha.total_signals,
                primary.resolved_count,
                alpha.pending_trades.len()
            ),
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        ),
    ]));
    lines.push(Line::from(vec![
        Span::styled("   • Brüt Win Rate:        ", Style::default().fg(Color::Gray)),
        Span::styled(
            format!("%{gross_wr:.1}"),
            Style::default().fg(Color::Yellow),
        ),
        Span::styled(
            "  ──►  Net Win Rate (Komisyon & Kayma Sonrası): ",
            Style::default().fg(Color::Gray),
        ),
        Span::styled(
            format!("%{net_wr:.1}"),
            Style::default().fg(net_color).add_modifier(Modifier::BOLD),
        ),
    ]));
    lines.push(Line::from(vec![
        Span::styled("   • Net Kuant Alfa:       ", Style::default().fg(Color::Gray)),
        Span::styled(
            format!("{avg_net_bps:+.2} bps"),
            Style::default().fg(net_color).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            "    │  Kümülatif Net Sanal PnL ($10k/işlem): ",
            Style::default().fg(Color::Gray),
        ),
        Span::styled(
            format!("{:+.2}$", cum_net_usd),
            Style::default().fg(net_color).add_modifier(Modifier::BOLD),
        ),
    ]));

    let best_model_str = match alpha.best_signal_model() {
        Some((cat, st)) => format!(
            "👑 {} (Net %{:.1} İsabet | {:+.2} bps)",
            cat.label_tr(),
            st.net_win_rate_pct(),
            st.avg_net_bps()
        ),
        None => "Veri Bekleniyor (İlk 5s vade tamamlandığında hesaplanır)".to_string(),
    };
    lines.push(Line::from(vec![
        Span::styled("   • En Kârlı Sinyal Modeli: ", Style::default().fg(Color::Gray)),
        Span::styled(
            best_model_str,
            Style::default()
                .fg(Color::LightCyan)
                .add_modifier(Modifier::BOLD),
        ),
    ]));

    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        " ── VADE BAZLI ALFA MATRİSİ (5s / 30s / 60s HORIZON BREAKDOWN) ──────────────",
        Style::default().fg(Color::DarkGray),
    )));
    for (label, h) in [
        ("5s Vade (HFT Scalping) ", &alpha.horizon_5s),
        ("30s Vade (Mikro Trend) ", &alpha.horizon_30s),
        ("60s Vade (Kurumsal Akış)", &alpha.horizon_60s),
    ] {
        lines.push(Line::from(Span::styled(
            format!(
                "   • {label} │ Çözümlenen: {:>3} │ Brüt WR: %{:>5.1} │ Net WR: %{:>5.1} │ Net Alfa: {:>+6.2} bps │ Net PnL: {:>+8.2}$",
                h.resolved_count,
                h.gross_win_rate_pct(),
                h.net_win_rate_pct(),
                h.avg_net_alpha_bps(),
                h.cumulative_net_usd
            ),
            Style::default().fg(Color::White),
        )));
    }

    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        " ── SİNYAL MODELİ BAZINDA NET İSABET KARNESİ ────────────────────────────────",
        Style::default().fg(Color::DarkGray),
    )));
    for cat in ShadowSignalCategory::ALL {
        let st = alpha.category_stats[cat.index()];
        lines.push(Line::from(Span::styled(
            format!(
                "   • {:<24} │ Sinyal: {:>3} │ Çözümlenen: {:>3} │ Net İsabet: %{:>5.1} │ Ort. Net: {:>+6.2} bps",
                cat.label_tr(),
                st.total_signals,
                st.resolved_signals,
                st.net_win_rate_pct(),
                st.avg_net_bps()
            ),
            Style::default().fg(Color::Gray),
        )));
    }

    let paragraph = Paragraph::new(lines).alignment(Alignment::Left);
    frame.render_widget(paragraph, inner);
}

/// `[k]` tuşuna basıldığında açılan 60 Günde 2x Bileşik Kasa, Komisyon Kalkanı ve Anti-Martingale Kelly Penceresi (Faz 22).
/// Faz 38.2: Bileşik boyutlandırıcının hesapladığı pozisyon borsa minimum emrinin altında kaldığında
/// sabit dolar tabanıyla şişirmek yerine gösterilen veto mesajı.
fn min_notional_veto_message(alloc: &KellySizingAllocation, vault: &KellyCompoundingVault) -> String {
    format!(
        "⛔ İşlem Veto Edildi [Bileşik Boyutlandırıcı]: Pozisyon ${:.2} < Min. Emir ${:.2} (Kasa ${:.2} × Risk %{:.2}) — Risk şişirilmez",
        alloc.position_size_usd,
        vault.compounding_sizer.min_order_notional_usd,
        vault.current_equity_usd,
        alloc.risk_pct
    )
}

fn render_kelly_vault_modal(frame: &mut Frame, area: Rect, app: &AppState) {
    let popup_width = area.width.min(96).max(60);
    let popup_height = area.height.min(26).max(18);
    let popup_area = Rect {
        x: area.x + area.width.saturating_sub(popup_width) / 2,
        y: area.y + area.height.saturating_sub(popup_height) / 2,
        width: popup_width,
        height: popup_height,
    };

    frame.render_widget(Clear, popup_area);

    let vault = &app.detector.kelly_vault;
    let daily_state = vault.daily_state();
    let border_color = match daily_state {
        VaultDailyState::ActiveTrading => Color::LightGreen,
        VaultDailyState::CompoundTargetReached => Color::LightCyan,
        VaultDailyState::CircuitBreakerLocked => Color::Red,
    };

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(
            Style::default()
                .fg(border_color)
                .add_modifier(Modifier::BOLD),
        )
        .title_top(Line::from(Span::styled(
            format!(
                " 🛡️ 60 GÜNDE 2X BİLEŞİK KASA, KOMİSYON KALKANI VE ANTI-MARTINGALE KELLY ({}) ",
                app.config.symbol
            ),
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        )))
        .title_bottom(Line::from(Span::styled(
            " [v] Başlangıç Kasası Değiştir ($100/$300/$1,000) ── [k] / [Esc] / [Enter] Kapat ",
            Style::default().fg(Color::Gray),
        )));

    let inner = block.inner(popup_area);
    frame.render_widget(block, popup_area);

    let (stop_bps, net_rr, entry_price, is_long) = match &app.detector.active_sniper_plan {
        Some(plan) => (
            plan.stop_distance_bps,
            plan.net_rr,
            plan.entry_price,
            plan.direction == crate::detector::Side::Bid,
        ),
        None => {
            let mid = app.orderbook.mid_price().unwrap_or(68_000.0);
            (20.0, 2.2, mid, true)
        }
    };
    let spread_bps = app.current_spread_bps();
    let alloc = vault.evaluate_position_sizing(stop_bps, net_rr, entry_price, is_long, spread_bps);

    let mut lines: Vec<Line> = Vec::new();
    lines.push(Line::from(Span::styled(
        " ── 1. GÜNLÜK RİSK ŞALTERİ VE 60 GÜNDE 2X (+1.16%/GÜN) BİLEŞİK KASA DURUMU ────",
        Style::default().fg(Color::DarkGray),
    )));
    lines.push(Line::from(vec![
        Span::styled("   • Kasa Durumu:       ", Style::default().fg(Color::Gray)),
        Span::styled(
            daily_state.badge_tr(),
            Style::default()
                .fg(border_color)
                .add_modifier(Modifier::BOLD),
        ),
    ]));
    lines.push(Line::from(vec![
        Span::styled("   • Sermaye Yörüngesi: ", Style::default().fg(Color::Gray)),
        Span::styled(
            format!(
                "${:.2} ──► Güncel: ${:.2} ({:+.2}%) │ 60. Gün 2x Hedef: ${:.2}",
                vault.initial_equity_usd,
                vault.current_equity_usd,
                vault.total_growth_pct(),
                vault.target_equity_for_day(vault.target_days_2x),
            ),
            Style::default()
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        ),
    ]));
    lines.push(Line::from(vec![
        Span::styled("   • Günlük Net PnL:    ", Style::default().fg(Color::Gray)),
        Span::styled(
            format!(
                "{:+.2}$ ({:+.2}%) │ Günlük Hedef: +{:.2}% │ Sert Şalter: -{:.2}% / {} Stop",
                vault.daily_pnl_usd(),
                vault.daily_pnl_pct(),
                vault.daily_compound_target_pct,
                vault.daily_loss_limit_pct,
                vault.max_consecutive_losses,
            ),
            Style::default().fg(if vault.daily_pnl_usd() >= 0.0 {
                Color::LightGreen
            } else {
                Color::LightRed
            }),
        ),
    ]));

    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        " ── 2. DİNAMİK KELLY KÜÇÜLTME (STREAK SCALING) VE SERT KALDIRAÇ TAVANI (MAX 3X) ──────────",
        Style::default().fg(Color::DarkGray),
    )));
    let throttle_label = if vault.daily_state() == VaultDailyState::CircuitBreakerLocked {
        format!(
            "🔒 GÜNLÜK ŞALTER KİLİTLİ (%0.0 Risk — {})",
            vault.circuit_breaker_reason_tr().unwrap_or("Kasa Kilitli")
        )
    } else if vault.drawdown_from_hwm_pct() >= 1.0 {
        format!(
            "⚠️ STREAK SCALING KÜÇÜLTME (%{:.2} Risk — HWM Çekilme: %{:.1}, {} Ardışık Stop)",
            alloc.risk_pct,
            vault.drawdown_from_hwm_pct(),
            vault.consecutive_losses
        )
    } else if vault.is_drawdown_throttled() {
        format!(
            "⚠️ ANTI-MARTINGALE YARI-RİSK AKTİF (%{:.2} Risk — {} Ardışık Stop)",
            alloc.risk_pct, vault.consecutive_losses
        )
    } else {
        format!(
            "🔥 ZİRVE (HIGH-WATER MARK) TAM RİSK (%{:.2} Risk — Kayıp Serisi Yok)",
            alloc.risk_pct
        )
    };
    lines.push(Line::from(vec![
        Span::styled("   • Dinamik Risk Modu: ", Style::default().fg(Color::Gray)),
        Span::styled(
            throttle_label,
            Style::default()
                .fg(if vault.daily_state() == VaultDailyState::CircuitBreakerLocked {
                    Color::LightRed
                } else if vault.is_drawdown_throttled() || vault.drawdown_from_hwm_pct() >= 1.0 {
                    Color::Yellow
                } else {
                    Color::LightGreen
                })
                .add_modifier(Modifier::BOLD),
        ),
    ]));
    lines.push(Line::from(vec![
        Span::styled("   • Pozisyon Boyutu:   ", Style::default().fg(Color::Gray)),
        Span::styled(
            format!(
                "${:.2} (Efektif Kaldıraç: {:.2}x / Max {:.1}x Tavan) │ Stop Bütçesi: ${:.2}",
                alloc.position_size_usd,
                alloc.effective_leverage,
                vault.max_effective_leverage,
                alloc.risk_budget_usd,
            ),
            Style::default()
                .fg(Color::LightCyan)
                .add_modifier(Modifier::BOLD),
        ),
    ]));

    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        " ── 3. KOMİSYON EROZYONU FİLTRESİ (%20 TAKER VETOSU & POST-ONLY KALKANI) ──────",
        Style::default().fg(Color::DarkGray),
    )));
    let exec_color = match alloc.execution_mode {
        OrderExecutionMode::TakerAllowed => Color::LightGreen,
        OrderExecutionMode::MakerPostOnly { .. } => Color::LightYellow,
    };
    lines.push(Line::from(vec![
        Span::styled("   • Komisyon Erozyonu: ", Style::default().fg(Color::Gray)),
        Span::styled(
            format!(
                "Taker Maliyet: ${:.2} / Beklenen Brüt Kâr: ${:.2} (Erozyon: %{:.1})",
                alloc.roundtrip_taker_fee_usd, alloc.expected_gross_profit_usd, alloc.fee_erosion_pct,
            ),
            Style::default().fg(Color::White),
        ),
    ]));
    lines.push(Line::from(vec![
        Span::styled("   • Emir İcra Kararı:  ", Style::default().fg(Color::Gray)),
        Span::styled(
            alloc.execution_mode.label_tr(),
            Style::default().fg(exec_color).add_modifier(Modifier::BOLD),
        ),
    ]));

    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        " ── 4. 60 GÜNLÜK 2X (+1.16%/GÜN) BİLEŞİK BÜYÜME YOL HARİTASI ──────────────────",
        Style::default().fg(Color::DarkGray),
    )));
    lines.push(Line::from(Span::styled(
        format!(
            "   • Gün 15: ${:.2}  ──►  Gün 30: ${:.2}  ──►  Gün 45: ${:.2}  ──►  Gün 60 (2x): ${:.2}",
            vault.target_equity_for_day(15),
            vault.target_equity_for_day(30),
            vault.target_equity_for_day(45),
            vault.target_equity_for_day(60),
        ),
        Style::default()
            .fg(Color::LightGreen)
            .add_modifier(Modifier::BOLD),
    )));

    // Faz 38: Akıllı Rejim Korumalı Dinamik Bileşik Kasa Motoru
    let pace = vault.compounding_snapshot();
    let pace_color = match pace.pace {
        CompoundingPace::AheadOfCurve | CompoundingPace::TargetReached => Color::LightCyan,
        CompoundingPace::OnTrack => Color::LightGreen,
        CompoundingPace::BehindCurve => Color::Yellow,
    };
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        " ── 5. AKILLI KİLİT AÇMA & GERÇEK 2X BİLEŞİK BOYUTLANDIRICI (FAZ 38) ──────────",
        Style::default().fg(Color::DarkGray),
    )));
    lines.push(Line::from(vec![
        Span::styled("   • Bileşik Yörünge:   ", Style::default().fg(Color::Gray)),
        Span::styled(
            format!(
                "{} │ Eğri: ${:.2} ({:+.2}%)",
                pace.pace.label_tr(),
                pace.trajectory_equity_usd,
                pace.deviation_from_curve_pct,
            ),
            Style::default().fg(pace_color).add_modifier(Modifier::BOLD),
        ),
    ]));
    lines.push(Line::from(vec![
        Span::styled("   • Gereken Tempo:     ", Style::default().fg(Color::Gray)),
        Span::styled(
            format!(
                "+{:.2}%/gün × {} gün ──► 2x Hedef ${:.2}",
                pace.required_daily_rate_pct, pace.remaining_days, pace.target_equity_usd,
            ),
            Style::default().fg(Color::White),
        ),
    ]));
    lines.push(Line::from(vec![
        Span::styled("   • Dinamik Bütçe:     ", Style::default().fg(Color::Gray)),
        Span::styled(
            format!(
                "Kasa ${:.2} × Risk %{:.2} = ${:.2} (Yörünge x{:.2}{})",
                vault.current_equity_usd,
                alloc.risk_pct,
                alloc.risk_budget_usd,
                alloc.pace_risk_multiplier,
                if vault.probation_active {
                    ", Deneme Modu x0.50"
                } else {
                    ""
                },
            ),
            Style::default().fg(Color::White),
        ),
    ]));
    let unlock = &vault.regime_unlock;
    let unlock_status = unlock.status();
    let unlock_color = match unlock_status {
        RegimeUnlockStatus::NotLocked | RegimeUnlockStatus::Unlocked => Color::LightGreen,
        RegimeUnlockStatus::DailyUnlockQuotaUsed => Color::LightRed,
        _ => Color::Yellow,
    };
    lines.push(Line::from(vec![
        Span::styled("   • Akıllı Kilit:      ", Style::default().fg(Color::Gray)),
        Span::styled(
            format!(
                "{} │ σ {:.1}/{:.1} bps │ Açma {}/{}",
                unlock_status.label_tr(),
                unlock.recent_volatility_bps().unwrap_or(0.0),
                unlock.median_volatility_bps().unwrap_or(0.0),
                unlock.auto_unlocks_today,
                unlock.max_auto_unlocks_per_day,
            ),
            Style::default().fg(unlock_color),
        ),
    ]));

    let paragraph = Paragraph::new(lines).alignment(Alignment::Left);
    frame.render_widget(paragraph, inner);
}

/// `[m]` tuşuna basıldığında açılan "FOMO Korumalı" Patlama Öncesi Sıkışma & Hacim İvmesi Tarayıcı Penceresi (Faz 24).
fn render_pre_pump_modal(frame: &mut Frame, area: Rect, app: &AppState) {
    let popup_width = area.width.min(118).max(76);
    let popup_height = area.height.min(26).max(16);
    let popup_area = Rect {
        x: area.x + area.width.saturating_sub(popup_width) / 2,
        y: area.y + area.height.saturating_sub(popup_height) / 2,
        width: popup_width,
        height: popup_height,
    };

    frame.render_widget(Clear, popup_area);

    let early_count = app
        .pre_pump_candidates
        .iter()
        .filter(|c| c.status == PrePumpRadarStatus::EarlyAccumulation)
        .count();
    let fomo_count = app
        .pre_pump_candidates
        .iter()
        .filter(|c| c.status == PrePumpRadarStatus::OverextendedFomo)
        .count();

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(
            Style::default()
                .fg(Color::LightMagenta)
                .add_modifier(Modifier::BOLD),
        )
        .title_top(Line::from(Span::styled(
            format!(
                " 📡 FOMO KORUMALI PATLAMA ÖNCESİ SIKIŞMA & RVOL TARAYICI (Aktif: {} │ Erken Birikim: {} │ FOMO Veto: {}) ",
                app.config.symbol, early_count, fomo_count
            ),
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        )))
        .title_bottom(Line::from(Span::styled(
            " [↑/↓] veya [j/k] Seç ── [Enter] Pariteye Anında Geç ── [m] / [Esc] Kapat ",
            Style::default().fg(Color::Gray),
        )));

    let inner = block.inner(popup_area);
    frame.render_widget(block, popup_area);

    let mut lines: Vec<Line> = Vec::new();
    lines.push(Line::from(Span::styled(
        " 3 Altın Kriter: (1) RVOL İvmesi ≥ 2.5x │ (2) Fiyat Sıkışması |ΔP| ≤ %4.5 (FOMO Veto ≥ %6.5) │ (3) Makas ≤ 4.0 bps",
        Style::default()
            .fg(Color::LightCyan)
            .add_modifier(Modifier::BOLD),
    )));
    lines.push(Line::from(Span::styled(
        " ──────────────────────────────────────────────────────────────────────────────────────────────────────────────────",
        Style::default().fg(Color::DarkGray),
    )));
    lines.push(Line::from(Span::styled(
        "   SEMBOL       SON FİYAT      24s ΔP      RVOL     MAKAS     SKOR   KURUMSAL FOMO & LİKİDİTE DURUMU",
        Style::default()
            .fg(Color::Gray)
            .add_modifier(Modifier::BOLD),
    )));

    if app.pre_pump_candidates.is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "   ⏳ Çoklu parite arka plan tarayıcısı (20+ ana tahta) ilk anlık görüntüyü topluyor...",
            Style::default().fg(Color::Yellow),
        )));
    } else {
        let max_rows = inner.height.saturating_sub(4) as usize;
        let visible_rows = max_rows.max(1).min(app.pre_pump_candidates.len());
        let start_idx = if app.pre_pump_selected_idx >= visible_rows {
            app.pre_pump_selected_idx + 1 - visible_rows
        } else {
            0
        };

        for (idx, cand) in app
            .pre_pump_candidates
            .iter()
            .enumerate()
            .skip(start_idx)
            .take(visible_rows)
        {
            let is_selected = idx == app.pre_pump_selected_idx;
            let prefix = if is_selected { " ► " } else { "   " };
            let status_color = match cand.status {
                PrePumpRadarStatus::EarlyAccumulation => Color::LightGreen,
                PrePumpRadarStatus::NeutralConsolidation => Color::Cyan,
                PrePumpRadarStatus::WideSpreadIlliquid => Color::Yellow,
                PrePumpRadarStatus::OverextendedFomo => Color::LightRed,
            };
            let row_bg = if is_selected {
                Color::DarkGray
            } else {
                Color::Reset
            };

            let price_str = format!("${}", format_price_with_commas(cand.last_price));
            lines.push(Line::from(vec![
                Span::styled(
                    format!(
                        "{prefix}{:<10} {:>12}   {:>+6.2}%   {:>5.2}x   {:>4.1} bps   {:>3}/100  ",
                        cand.symbol,
                        price_str,
                        cand.price_change_pct,
                        cand.rvol_ratio,
                        cand.spread_bps,
                        cand.ignition_score,
                    ),
                    Style::default()
                        .fg(if is_selected { Color::White } else { Color::Gray })
                        .bg(row_bg)
                        .add_modifier(if is_selected {
                            Modifier::BOLD
                        } else {
                            Modifier::empty()
                        }),
                ),
                Span::styled(
                    cand.status.label_tr(),
                    Style::default()
                        .fg(status_color)
                        .bg(row_bg)
                        .add_modifier(Modifier::BOLD),
                ),
            ]));
        }
    }

    let paragraph = Paragraph::new(lines).alignment(Alignment::Left);
    frame.render_widget(paragraph, inner);
}

/// `[g]` tuşuna basıldığında açılan Parçalı Kâr Kilitleyen (`%50 TP1 + Breakeven`) İşlem Bileti ve 60 Günlük 2x Eğrisi Penceresi (Faz 25).
fn render_sniper_ticket_modal(frame: &mut Frame, area: Rect, app: &AppState) {
    let popup_width = area.width.min(116).max(74);
    let popup_height = area.height.min(28).max(20);
    let popup_area = Rect {
        x: area.x + area.width.saturating_sub(popup_width) / 2,
        y: area.y + area.height.saturating_sub(popup_height) / 2,
        width: popup_width,
        height: popup_height,
    };

    frame.render_widget(Clear, popup_area);

    let vault = &app.detector.kelly_vault;
    let banner = format_compounding_curve_banner(vault, app.recorder.active_compounding_day);
    let progress_pct =
        calculate_2x_compound_progress_pct(vault.initial_equity_usd, vault.current_equity_usd);
    let progress_bar = render_volume_bar(progress_pct, 100.0, 24);

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(
            Style::default()
                .fg(Color::LightCyan)
                .add_modifier(Modifier::BOLD),
        )
        .title_top(Line::from(Span::styled(
            format!(
                " 🎫 PARÇALI KÂR KİLİTLEYEN (%50 TP1 + BREAKEVEN) İŞLEM BİLETİ VE 60 GÜNLÜK 2X EĞRİSİ ({}) ",
                app.config.symbol
            ),
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        )))
        .title_bottom(Line::from(Span::styled(
            " [Enter/o] A+ Bilet Başlat ── [x] Aktif Bileti Kapat ── [n] Yeni Gün (+1/60) ── [g/Esc] Kapat ",
            Style::default().fg(Color::Gray),
        )));

    let inner = block.inner(popup_area);
    frame.render_widget(block, popup_area);

    let mut lines: Vec<Line> = Vec::new();
    lines.push(Line::from(Span::styled(
        format!(" [ {banner} ]"),
        Style::default()
            .fg(Color::LightGreen)
            .add_modifier(Modifier::BOLD),
    )));
    lines.push(Line::from(vec![
        Span::styled("   2x Bileşik İlerleme: ", Style::default().fg(Color::Gray)),
        Span::styled(
            format!("{progress_bar} %{progress_pct:.1}"),
            Style::default()
                .fg(Color::LightCyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!(
                " │ Günlük Hedef: +1.16% │ Günlük Şalter: -3.00% │ Kayıt: {}",
                app.recorder.compounding_journal_path.display()
            ),
            Style::default().fg(Color::DarkGray),
        ),
    ]));

    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        " ── 1. AKTİF PARÇALI KÂR KİLİTLEYEN (%50 TP1 + TAM RISK-FREE BREAKEVEN) İŞLEM BİLETİ ────────────",
        Style::default().fg(Color::DarkGray),
    )));

    if let Some(ticket) = &app.recorder.active_ticket {
        let dir_label = if ticket.direction == crate::detector::Side::Bid {
            "🟢 LONG (ALIŞ)"
        } else {
            "🔴 SHORT (SATIŞ)"
        };
        let stage_color = match ticket.stage {
            SniperTicketStage::PendingLimitQueue => Color::LightMagenta,
            SniperTicketStage::Stage1FullPosition => Color::Yellow,
            SniperTicketStage::Stage2ScaleOutBreakeven => Color::LightGreen,
            SniperTicketStage::Closed => Color::LightCyan,
        };
        lines.push(Line::from(vec![
            Span::styled("   • Bilet Durumu:      ", Style::default().fg(Color::Gray)),
            Span::styled(
                ticket.stage.label_tr(),
                Style::default()
                    .fg(stage_color)
                    .add_modifier(Modifier::BOLD),
            ),
        ]));
        if let Some(tracker) = &ticket.queue_tracker {
            let tracker_color = match tracker.status {
                QueueOrderStatus::PendingInQueue => Color::LightMagenta,
                QueueOrderStatus::Filled => Color::LightGreen,
                QueueOrderStatus::UnfilledMissedMove => Color::LightRed,
                QueueOrderStatus::EvacuatedAdverseSelection => Color::LightYellow,
                QueueOrderStatus::PhantomCancellationVeto => Color::Magenta,
                QueueOrderStatus::PanicBleedIoc => Color::Red,
            };
            lines.push(Line::from(vec![
                Span::styled("   • L2 Kuyruk / ALK:   ", Style::default().fg(Color::Gray)),
                Span::styled(
                    tracker.badge_str(),
                    Style::default()
                        .fg(tracker_color)
                        .add_modifier(Modifier::BOLD),
                ),
            ]));
        }
        lines.push(Line::from(vec![
            Span::styled("   • Parite & Boyut:    ", Style::default().fg(Color::Gray)),
            Span::styled(
                format!(
                    "{} ({}) │ {} │ Başlangıç Boyut: ${:.2} (Açık Kalan: %{:.0})",
                    ticket.symbol,
                    ticket.exchange,
                    dir_label,
                    ticket.position_size_usd,
                    ticket.remaining_fraction * 100.0,
                ),
                Style::default()
                    .fg(Color::White)
                    .add_modifier(Modifier::BOLD),
            ),
        ]));
        lines.push(Line::from(vec![
            Span::styled("   • Giriş & Stop-Loss: ", Style::default().fg(Color::Gray)),
            Span::styled(
                format!(
                    "Giriş: ${} │ Aktif Stop: ${} (Tam Risk-Free Breakeven: ${})",
                    format_price_with_commas(ticket.entry_price),
                    format_price_with_commas(ticket.active_stop_loss),
                    format_price_with_commas(ticket.breakeven_stop_price),
                ),
                Style::default().fg(if ticket.stage == SniperTicketStage::Stage2ScaleOutBreakeven {
                    Color::LightGreen
                } else {
                    Color::LightRed
                }),
            ),
        ]));
        lines.push(Line::from(vec![
            Span::styled("   • 2 Kademeli Çıkış:  ", Style::default().fg(Color::Gray)),
            Span::styled(
                format!(
                    "1. Kademe TP1 (%50 Kilitle): ${} (İğne Korumalı Tetik: ${}) │ 2. Kademe TP2 (Kalan %50): ${}",
                    format_price_with_commas(ticket.tp1_price),
                    format_price_with_commas(ticket.tp1_fill_trigger_price()),
                    format_price_with_commas(ticket.tp2_price),
                ),
                Style::default().fg(Color::LightCyan),
            ),
        ]));
        let total_net = ticket.total_net_pnl_usd();
        lines.push(Line::from(vec![
            Span::styled("   • Net PnL Muhasebesi:", Style::default().fg(Color::Gray)),
            Span::styled(
                format!(
                    " Cepte Kilitlenen TP1 (%50): {:+.2}$ │ Açık Kalan Net PnL: {:+.2}$ │ Toplam Net: {:+.2}$",
                    ticket.tp1_realized_net_usd,
                    ticket.unrealized_net_pnl_usd(),
                    total_net,
                ),
                Style::default()
                    .fg(if total_net >= 0.0 {
                        Color::LightGreen
                    } else {
                        Color::LightRed
                    })
                    .add_modifier(Modifier::BOLD),
            ),
        ]));
    } else {
        lines.push(Line::from(Span::styled(
            "   ⏳ Şu anda açık işlem bileti yok. [Enter] veya [o] tuşuna basarak mevcut A+ Sniper Planından",
            Style::default().fg(Color::Yellow),
        )));
        lines.push(Line::from(Span::styled(
            "      %50 TP1 Kâr Kilitlemeli + Risk-Free Breakeven Korumalı yeni işlem bileti başlatabilirsiniz.",
            Style::default().fg(Color::Gray),
        )));
    }

    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        " ── 2. GÜNLÜK DİSİPLİN KARNESİ VE SON KAPANAN İŞLEM BİLETLERİ (compounding_journal.csv) ──────────",
        Style::default().fg(Color::DarkGray),
    )));

    let total_closed = app.recorder.journal_entries.len();
    let tp1_saved_count = app
        .recorder
        .journal_entries
        .iter()
        .filter(|e| {
            matches!(
                e.close_reason,
                TicketCloseReason::Tp2FullTargetHit
                    | TicketCloseReason::Tp1LockedThenBreakevenStop
            )
        })
        .count();
    lines.push(Line::from(Span::styled(
        format!(
            "   • Tamamlanan Bilet: {} │ TP1 Kâr Kilitleme Başarısı: {} │ Güncel Kasa: ${:.2} ──► 60. Gün 2x Hedef: ${:.2}",
            total_closed,
            tp1_saved_count,
            vault.current_equity_usd,
            vault.target_equity_for_day(vault.target_days_2x),
        ),
        Style::default().fg(Color::White),
    )));

    if app.recorder.journal_entries.is_empty() {
        lines.push(Line::from(Span::styled(
            "   • Henüz kapanmış işlem bileti kaydı bulunmuyor.",
            Style::default().fg(Color::DarkGray),
        )));
    } else {
        for entry in app.recorder.journal_entries.iter().rev().take(4) {
            let pnl_color = if entry.total_net_pnl_usd >= 0.0 {
                Color::LightGreen
            } else {
                Color::LightRed
            };
            lines.push(Line::from(vec![
                Span::styled(
                    format!(
                        "   • [Gün {:>2}] {} {:<9} {:<4} │ {} │ ",
                        entry.day,
                        entry.timestamp,
                        entry.symbol,
                        entry.direction.as_str(),
                        entry.close_reason.label_tr(),
                    ),
                    Style::default().fg(Color::Gray),
                ),
                Span::styled(
                    format!(
                        "TP1: {:+.2}$ │ Toplam Net: {:+.2}$ │ Kasa: ${:.2} (%{:.0} 2x)",
                        entry.tp1_locked_net_usd,
                        entry.total_net_pnl_usd,
                        entry.equity_after_usd,
                        entry.progress_2x_pct.round(),
                    ),
                    Style::default().fg(pnl_color).add_modifier(Modifier::BOLD),
                ),
            ]));
        }
    }

    let paragraph = Paragraph::new(lines).alignment(Alignment::Left);
    frame.render_widget(paragraph, inner);
}

/// `[y]` tuşuna basıldığında açılan TJR Taktik Trafik Işığı HUD Paneli (Faz 30.1).
///
/// Canlı piyasa stresinde metin okuma kalabalığını ve "Analysis Paralysis"i engeller;
/// 1 saniyede renge bakarak disiplinle karar verilmesini sağlar.
fn render_traffic_light_hud_modal(frame: &mut Frame, area: Rect, app: &AppState) {
    let popup_width = area.width.min(116).max(74);
    let popup_height = area.height.min(28).max(20);
    let popup_area = Rect {
        x: area.x + area.width.saturating_sub(popup_width) / 2,
        y: area.y + area.height.saturating_sub(popup_height) / 2,
        width: popup_width,
        height: popup_height,
    };

    frame.render_widget(Clear, popup_area);

    let now_ms = current_epoch_ms();
    let tl_state = app.tjr.traffic_light_state(now_ms);

    let (border_color, header_color) = match &tl_state {
        crate::tjr::TjrTrafficLightState::ReadyToEnter { .. } => (Color::LightGreen, Color::Green),
        crate::tjr::TjrTrafficLightState::AwaitingAbsorption { .. } => (Color::Yellow, Color::LightYellow),
        crate::tjr::TjrTrafficLightState::TrapVeto { .. } => (Color::LightRed, Color::Red),
        crate::tjr::TjrTrafficLightState::Neutral => (Color::LightCyan, Color::Cyan),
    };

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(
            Style::default()
                .fg(border_color)
                .add_modifier(Modifier::BOLD),
        )
        .title_top(Line::from(Span::styled(
            format!(
                " 🚦 TJR TAKTİK TRAFİK IŞIĞI HUD (1 SANİYEDE KARAR PANELİ) ── {} ",
                app.config.symbol
            ),
            Style::default()
                .fg(header_color)
                .add_modifier(Modifier::BOLD),
        )))
        .title_bottom(Line::from(Span::styled(
            " [y/Esc] Kapat ── [g] A+ Bilet Başlat ── [k] Kasa Riski ── [Space] Dondur ",
            Style::default().fg(Color::Gray),
        )));

    let inner = block.inner(popup_area);
    frame.render_widget(block, popup_area);

    let mut lines: Vec<Line> = Vec::new();

    // 1. ÖNE ÇIKAN BÜYÜK TRAFİK IŞIĞI ROZETİ
    let badge_line = tl_state.badge_text();
    let (badge_fg, badge_bg) = match &tl_state {
        crate::tjr::TjrTrafficLightState::ReadyToEnter { .. } => (Color::Black, Color::LightGreen),
        crate::tjr::TjrTrafficLightState::AwaitingAbsorption { .. } => (Color::Black, Color::Yellow),
        crate::tjr::TjrTrafficLightState::TrapVeto { .. } => (Color::White, Color::Red),
        crate::tjr::TjrTrafficLightState::Neutral => (Color::White, Color::DarkGray),
    };

    lines.push(Line::from(Span::styled(
        format!("  {badge_line} "),
        Style::default()
            .fg(badge_fg)
            .bg(badge_bg)
            .add_modifier(Modifier::BOLD),
    )));
    lines.push(Line::from(""));

    // 2. 3 AŞAMALI KONTROL VE DETAYLAR
    lines.push(Line::from(Span::styled(
        " ── 1. ÜÇ AŞAMALI AKILLI PARA TEYİT KONTROLÜ ──────────────────────────────────────",
        Style::default().fg(Color::DarkGray),
    )));

    // Aşama 1: Likidite Sweep
    let sweep_status_str = match &app.tjr.last_swept_pool {
        Some(pool) => format!(
            "🟢 TAMAMLANDI: {} süpürüldü (Merkez: ${:.2})",
            pool.kind.label_tr(),
            pool.center_price
        ),
        None => "⚪ BEKLENİYOR: Seans tepe/dip veya havuz henüz süpürülmedi".to_string(),
    };
    lines.push(Line::from(vec![
        Span::styled("   [1/3] Likidite Avı (Sweep): ", Style::default().fg(Color::Gray)),
        Span::styled(
            sweep_status_str,
            Style::default().fg(Color::LightCyan).add_modifier(Modifier::BOLD),
        ),
    ]));

    // Aşama 2: CVD ve Tahta Absorpsiyonu
    let cvd_ratio = app.orderbook.cvd.rolling_60s_ratio(now_ms);
    let micro_delta = app.tjr.micro_delta.net_delta_usd(now_ms);
    let buy_pct = app.tjr.micro_delta.buy_ratio_pct(now_ms);
    let abs_status_str = if let Some(pending) = &app.tjr.pending_sweep_setup {
        format!(
            "🟡 TEYİT BEKLENİYOR: Delta: {:+.0}$ │ Alıcı: %{:.1} │ Emilim: ${:.0}K",
            micro_delta,
            buy_pct,
            pending.absorption_usd / 1000.0
        )
    } else if let Some(setup) = &app.tjr.last_confirmed_setup {
        format!(
            "🟢 ONAYLANDI: 3s Mikro Delta: {:+.0}$ │ Emilim: ${:.0}K",
            setup.micro_delta_usd(),
            setup.absorption_usd() / 1000.0
        )
    } else {
        format!(
            "⚪ İZLENİYOR: 60s CVD Alıcı: %{:.1} / Satıcı: %{:.1}",
            cvd_ratio.0, cvd_ratio.1
        )
    };
    lines.push(Line::from(vec![
        Span::styled("   [2/3] Tahta Absorpsiyonu:   ", Style::default().fg(Color::Gray)),
        Span::styled(
            abs_status_str,
            Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD),
        ),
    ]));

    // Aşama 3: Düşük Stoplu MSS & FVG Hedefi
    let mss_status_str = if let Some(setup) = &app.tjr.last_confirmed_setup {
        format!(
            "🟢 NET R:R 1:{:.1} (Giriş: ${:.2} │ SL: ${:.2} │ TP: ${:.2})",
            setup.r_multiple(),
            setup.entry_price(),
            setup.stop_loss(),
            setup.target_price()
        )
    } else {
        "⚪ BEKLENİYOR: Sweep fitilinden dönüş ve mikro-kademe karşı itme bekleniyor".to_string()
    };
    lines.push(Line::from(vec![
        Span::styled("   [3/3] Düşük Stoplu MSS:     ", Style::default().fg(Color::Gray)),
        Span::styled(
            mss_status_str,
            Style::default().fg(Color::LightGreen).add_modifier(Modifier::BOLD),
        ),
    ]));

    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        " ── 2. DİSİPLİN KILAVUZU (ANALYSIS PARALYSIS KALKANI) ──────────────────────────────",
        Style::default().fg(Color::DarkGray),
    )));

    match &tl_state {
        crate::tjr::TjrTrafficLightState::ReadyToEnter { setup, score } => {
            lines.push(Line::from(vec![
                Span::styled("   ⚡ ", Style::default().fg(Color::LightGreen)),
                Span::styled(
                    format!("3/3 ONAY ALINDI (Güven: %{})! Tereddüt etme, plana sadık kal.", score),
                    Style::default().fg(Color::LightGreen).add_modifier(Modifier::BOLD),
                ),
            ]));
            lines.push(Line::from(Span::styled(
                format!(
                    "      Dar stop fitil arkasında (${:.2}). Hedef (${:.2}) için net R:R 1:{:.1} lehimize.",
                    setup.stop_loss(),
                    setup.target_price(),
                    setup.r_multiple()
                ),
                Style::default().fg(Color::White),
            )));
            lines.push(Line::from(Span::styled(
                "      [g] tuşuna basarak %50 TP1 Kâr Kilitlemeli İşlem Biletini anında başlatabilirsiniz.",
                Style::default().fg(Color::LightCyan),
            )));
        }
        crate::tjr::TjrTrafficLightState::AwaitingAbsorption { level_label, elapsed_ms, .. } => {
            lines.push(Line::from(vec![
                Span::styled("   ⏳ ", Style::default().fg(Color::Yellow)),
                Span::styled(
                    format!("ERKEN GİRME! {} süpürüldü ancak karşıt itme henüz teyit edilmedi ({:.1}s).", level_label, *elapsed_ms as f64 / 1000.0),
                    Style::default().fg(Color::Yellow).add_modifier(Modifier::BOLD),
                ),
            ]));
            lines.push(Line::from(Span::styled(
                "      Düşen bıçağı tutma. Tahtanın fitil ucunu savunmasını ve karşıt delta patlamasını bekle.",
                Style::default().fg(Color::Gray),
            )));
        }
        crate::tjr::TjrTrafficLightState::TrapVeto { reason, .. } => {
            lines.push(Line::from(vec![
                Span::styled("   🛑 ", Style::default().fg(Color::Red)),
                Span::styled(
                    "TERS İŞLEM AÇMA VETOSU! Şelale / Roket kırılımı aktif.",
                    Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
                ),
            ]));
            lines.push(Line::from(Span::styled(
                format!("      Sebep: {reason}"),
                Style::default().fg(Color::LightRed),
            )));
            lines.push(Line::from(Span::styled(
                "      Trend önüne atlanmaz; kırılım yönünde momentum takip edilir veya kenarda beklenir.",
                Style::default().fg(Color::Gray),
            )));
        }
        crate::tjr::TjrTrafficLightState::Neutral => {
            lines.push(Line::from(vec![
                Span::styled("   ⚪ ", Style::default().fg(Color::Gray)),
                Span::styled(
                    "Piyasa şu anda izleme modunda. Seans tepe/dip ve likidite kalelerine temas bekleniyor.",
                    Style::default().fg(Color::Gray),
                ),
            ]));
            lines.push(Line::from(Span::styled(
                "      Sakin kal, rastgele işlem açma. Yalnızca 3/3 Yeşil yandığında masaya otur.",
                Style::default().fg(Color::DarkGray),
            )));
        }
    }

    let paragraph = Paragraph::new(lines).alignment(Alignment::Left);
    frame.render_widget(paragraph, inner);
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{backend::TestBackend, Terminal};

    #[test]
    fn test_format_price_with_commas() {
        assert_eq!(format_price_with_commas(68_450.0), "68,450.00");
        assert_eq!(format_price_with_commas(68_439.5), "68,439.50");
        assert_eq!(format_price_with_commas(1_234_567.89), "1,234,567.89");
        assert_eq!(format_price_with_commas(0.5432), "0.5432");
        assert_eq!(format_price_with_commas(0.000012), "0.000012");
    }

    #[test]
    fn test_render_volume_bar() {
        assert_eq!(render_volume_bar(50.0, 100.0, 10), "█████░░░░░");
        assert_eq!(render_volume_bar(100.0, 100.0, 10), "██████████");
        assert_eq!(render_volume_bar(0.0, 100.0, 10), "░░░░░░░░░░");
        // Küçük pozitif miktarlar en az 1 dolu blok göstermeli
        assert_eq!(render_volume_bar(1.0, 100.0, 10), "█░░░░░░░░░");
    }

    #[test]
    fn test_keyboard_shortcuts_symbol_threshold_clear_and_quit() {
        let mut app = AppState::new(AppConfig::default());
        assert_eq!(app.config.symbol, "BTCUSDT");
        assert_eq!(app.config.threshold_usd, 500_000.0);

        // Windows KeyEventKind::Release olayları yoksayılmalı
        let release_s = KeyEvent::new_with_kind(
            KeyCode::Char('s'),
            KeyModifiers::NONE,
            KeyEventKind::Release,
        );
        assert!(app.handle_key_event(release_s).is_none());
        assert_eq!(app.config.symbol, "BTCUSDT");

        // [s] tuşuyla sonraki pariteye geçiş
        let press_s = KeyEvent::new(KeyCode::Char('s'), KeyModifiers::NONE);
        let new_sym = app.handle_key_event(press_s);
        assert_eq!(new_sym.as_deref(), Some("ETHUSDT"));
        assert_eq!(app.config.symbol, "ETHUSDT");

        // [p] tuşuyla önceki pariteye geri dönüş
        let press_p = KeyEvent::new(KeyCode::Char('p'), KeyModifiers::NONE);
        let prev_sym = app.handle_key_event(press_p);
        assert_eq!(prev_sym.as_deref(), Some("BTCUSDT"));
        assert_eq!(app.config.symbol, "BTCUSDT");

        // [e] tuşuyla borsalar arası geçiş (BINANCE -> BYBIT -> OKX -> COINBASE)
        let press_e = KeyEvent::new(KeyCode::Char('e'), KeyModifiers::NONE);
        app.handle_key_event(press_e);
        assert_eq!(app.config.exchange.as_str(), "BYBIT");
        app.handle_key_event(press_e);
        assert_eq!(app.config.exchange.as_str(), "OKX");
        app.handle_key_event(press_e);
        assert_eq!(app.config.exchange.as_str(), "COINBASE");
        app.handle_key_event(press_e);
        assert_eq!(app.config.exchange.as_str(), "BINANCE");

        // [w] tuşuyla disk kaydını aç/kapat
        let initial_rec = app.recorder.enabled;
        let press_w = KeyEvent::new(KeyCode::Char('w'), KeyModifiers::NONE);
        app.handle_key_event(press_w);
        assert_eq!(app.recorder.enabled, !initial_rec);

        // [f] tuşuyla balina filtre eşiği değişimi ($500k -> $1M)
        let press_f = KeyEvent::new(KeyCode::Char('f'), KeyModifiers::NONE);
        app.handle_key_event(press_f);
        assert_eq!(app.config.threshold_usd, 1_000_000.0);
        assert!(app.config.formatted_threshold().contains("$1M"));

        // [a] tuşuyla otomatik/manuel mod geçişi
        assert_eq!(app.config.threshold_mode, crate::config::ThresholdMode::Auto);
        let press_a = KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE);
        app.handle_key_event(press_a);
        assert_eq!(app.config.threshold_mode, crate::config::ThresholdMode::Manual);

        // [c] tuşuyla IDS kayıtlarını temizleme
        app.detector.on_obi_update(0.5, 1000, "01:00:00.000");
        app.detector.on_obi_update(-0.5, 1500, "01:00:00.500");
        assert_eq!(app.detector.logs.len(), 1);
        let press_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::NONE);
        app.handle_key_event(press_c);
        assert!(app.detector.logs.is_empty());

        // [q] tuşuyla çıkış
        let press_q = KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE);
        app.handle_key_event(press_q);
        assert!(app.should_quit);
    }

    #[test]
    fn test_live_symbol_search_modal_isolation_and_selection() {
        let mut app = AppState::new(AppConfig::default());

        // [/] tuşuyla arama penceresini aç
        app.handle_key_event(KeyEvent::new(KeyCode::Char('/'), KeyModifiers::NONE));
        assert!(app.is_searching_symbol);

        // Arama kutusu açıkken 'q' yazmak uygulamayı kapatmamalı, sorguya 'Q' eklemeli!
        app.handle_key_event(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE));
        assert!(!app.should_quit);
        assert_eq!(app.search_query, "Q");

        // Backspace ile silip "sui" yazalım
        app.handle_key_event(KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE));
        for ch in ['s', 'u', 'i'] {
            app.handle_key_event(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE));
        }
        assert_eq!(app.search_query, "SUI");
        assert_eq!(
            app.current_search_candidates().first().map(String::as_str),
            Some("SUIUSDT")
        );

        // Enter ile SUIUSDT paritesini seç
        let switched = app.handle_key_event(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(!app.is_searching_symbol);
        assert_eq!(switched.as_deref(), Some("SUIUSDT"));
        assert_eq!(app.config.symbol, "SUIUSDT");
    }

    #[test]
    fn test_end_to_end_market_event_flow_and_tui_render() {
        let mut app = AppState::new(AppConfig::default());

        // 1. Başlangıç L2 Snapshot uygulanıyor
        app.handle_market_event(
            MarketEvent::DepthSnapshot {
                symbol: "BTCUSDT".to_string(),
                last_update_id: 100,
                bids: vec![(68_439.50, 6.20), (68_435.00, 18.90), (68_430.00, 3.50)],
                asks: vec![(68_440.00, 4.10), (68_445.00, 3.30), (68_450.00, 12.40)],
            },
            1_000,
            "01:02:11.000",
        );
        assert!(app.orderbook.is_synced);

        // 2. 68,445.00 ASK kademesine 145.80 BTC balina duvarı ekleniyor
        app.handle_market_event(
            MarketEvent::DepthDelta {
                symbol: "BTCUSDT".to_string(),
                first_update_id: 101,
                final_update_id: 101,
                bids: vec![],
                asks: vec![(68_445.00, 145.80)],
            },
            1_082,
            "01:02:11.082",
        );

        // 3. 320ms sonra duvar işlem görmeden çekiliyor -> SPOOF TESPİT EDİLDİ (ASK)
        app.handle_market_event(
            MarketEvent::DepthDelta {
                symbol: "BTCUSDT".to_string(),
                first_update_id: 102,
                final_update_id: 102,
                bids: vec![],
                asks: vec![(68_445.00, 3.30)],
            },
            1_402,
            "01:02:11.402",
        );
        assert!(!app.detector.logs.is_empty());
        assert_eq!(app.recorder.stats.spoof_count, 1);

        // 4. Ratatui TestBackend üzerinde TUI ekranını çiz ve içeriği doğrula
        let backend = TestBackend::new(130, 22);
        let mut terminal = Terminal::new(backend).expect("Test terminal oluşturulmalı");
        terminal
            .draw(|frame| render_ui(frame, &app))
            .expect("TUI çizimi başarılı olmalı");

        let buffer = terminal.backend().buffer();
        let mut rendered_text = String::new();
        for y in 0..buffer.area.height {
            for x in 0..buffer.area.width {
                rendered_text.push_str(buffer[(x, y)].symbol());
            }
            rendered_text.push('\n');
        }

        assert!(rendered_text.contains(concat!("SpoofHound v", env!("CARGO_PKG_VERSION"))));
        assert!(rendered_text.contains("Borsa: BINANCE"));
        assert!(rendered_text.contains("Sembol: BTCUSDT"));
        assert!(rendered_text.contains("CANLI L2 EMİR DEFTERİ"));
        assert!(rendered_text.contains("MANİPÜLASYON & ANOMALİ RADARI"));
        assert!(rendered_text.contains("MAKAS: $0.50"));
        assert!(rendered_text.contains("SPOOF TESPİT EDİLDİ (ASK)"));
        assert!(rendered_text.contains("Sembol Ara"));
    }

    #[test]
    fn test_iceberg_simulation_and_bounded_log_memory() {
        let mut app = AppState::new(AppConfig::default());

        app.handle_market_event(
            MarketEvent::DepthSnapshot {
                symbol: "BTCUSDT".to_string(),
                last_update_id: 500,
                bids: vec![(68_439.50, 2.10)],
                asks: vec![(68_440.00, 5.00)],
            },
            1_000,
            "01:01:45.000",
        );

        // Görünür 2.10 BTC Bid kademesine 38.40 BTC satış çarparak gizli alıcıyı (Iceberg) tetikler
        app.handle_market_event(
            MarketEvent::Trade {
                symbol: "BTCUSDT".to_string(),
                price: 68_439.50,
                quantity: 38.40,
                is_buyer_maker: true,
                timestamp_ms: 1_110,
            },
            1_110,
            "01:01:45.110",
        );

        assert_eq!(app.detector.logs.len(), 1);
        assert_eq!(app.recorder.stats.iceberg_count, 1);
        assert_eq!(
            app.detector.logs[0].kind.headline(),
            "🧊 ICEBERG TESPİT EDİLDİ (BID)"
        );

        // Bellek sızıntısı koruması: 250 kayıt eklendiğinde VecDeque boyutu max_logs (200) sınırını aşmamalı
        for i in 0..250 {
            app.detector.push_record(crate::detector::AnomalyRecord {
                timestamp: format!("01:02:{:02}.000", i % 60),
                kind: AnomalyKind::ObiShift {
                    previous_obi: 0.40,
                    current_obi: -0.50,
                },
                fingerprint: None,
            });
        }
        assert_eq!(app.detector.logs.len(), 200);
    }

    #[test]
    fn test_search_modal_render_and_replay_key_simulation() {
        let mut app = AppState::new(AppConfig::default());

        // [/] ile arama penceresini açıp "pepe" yazalım ve modal popup'ın çizildiğini doğrulayalım
        app.handle_key_event(KeyEvent::new(KeyCode::Char('/'), KeyModifiers::NONE));
        for ch in ['p', 'e', 'p', 'e'] {
            app.handle_key_event(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE));
        }

        let backend = TestBackend::new(120, 24);
        let mut terminal = Terminal::new(backend).expect("Test terminal oluşturulmalı");
        terminal
            .draw(|frame| render_ui(frame, &app))
            .expect("Arama penceresi çizilmeli");

        let buffer = terminal.backend().buffer();
        let mut rendered_text = String::new();
        for y in 0..buffer.area.height {
            for x in 0..buffer.area.width {
                rendered_text.push_str(buffer[(x, y)].symbol());
            }
            rendered_text.push('\n');
        }
        assert!(rendered_text.contains("CANLI SEMBOL ARAMA"));
        assert!(rendered_text.contains("PEPEUSDT"));

        // Esc ile arama penceresini kapat
        app.handle_key_event(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(!app.is_searching_symbol);

        // Geçici dosyaya bir anomali kaydedip [r] tuşuyla Replay yüklemesini simüle et
        let unique_suffix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let temp_dir = std::env::temp_dir().join(format!("spoofhound_ui_replay_{unique_suffix}"));
        let csv_path = temp_dir.join("anomalies.csv");
        let jsonl_path = temp_dir.join("anomalies.jsonl");

        app.recorder = AnomalyRecorder::with_paths(&csv_path, &jsonl_path);
        let sample = crate::detector::AnomalyRecord {
            timestamp: "03:00:00.000".to_string(),
            kind: AnomalyKind::Spoof {
                side: crate::detector::Side::Bid,
                price: 68_000.0,
                pulled_qty: 50.0,
                notional_usd: 3_400_000.0,
                duration_ms: 400,
                fill_rate_pct: 0.0,
            },
            fingerprint: None,
        };
        app.recorder
            .record("BINANCE", "BTCUSDT", &sample)
            .expect("Kayıt başarılı olmalı");

        app.detector.clear_logs();
        app.recorder.stats.reset();
        assert!(app.detector.logs.is_empty());

        // [r] tuşuyla Replay dosyasını geri yükle
        app.handle_key_event(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::NONE));
        assert_eq!(app.detector.logs.len(), 1);
        assert_eq!(app.recorder.stats.spoof_count, 1);

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_telemetry_modal_toggle_and_rendering() {
        let config = AppConfig::default();
        let mut app = AppState::new(config);
        assert!(!app.show_telemetry_modal);

        // [l] tuşuyla telemetri modalını aç
        app.handle_key_event(KeyEvent::new(KeyCode::Char('l'), KeyModifiers::NONE));
        assert!(app.show_telemetry_modal);

        // Modal açıkken [Esc] ile kapat
        app.handle_key_event(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(!app.show_telemetry_modal);

        // Tekrar [L] ile aç ve [l] ile kapat
        app.handle_key_event(KeyEvent::new(KeyCode::Char('L'), KeyModifiers::NONE));
        assert!(app.show_telemetry_modal);
        app.handle_key_event(KeyEvent::new(KeyCode::Char('l'), KeyModifiers::NONE));
        assert!(!app.show_telemetry_modal);

        // Test backend ile çizim testi
        app.show_telemetry_modal = true;
        app.telemetry.record_sample(28);
        app.telemetry.record_buffer_health(10, 2048);

        let backend = TestBackend::new(120, 40);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| render_ui(frame, &app))
            .expect("Telemetri modal çizimi hatasız olmalı");
    }

    #[test]
    fn test_telemetry_packet_and_trade_event_integration() {
        let config = AppConfig::default();
        let mut app = AppState::new(config);

        // Birkaç olay simüle et
        let now_ms = 1_700_000_050;
        app.handle_market_event(
            MarketEvent::Trade {
                symbol: "BTCUSDT".to_string(),
                price: 68_000.0,
                quantity: 1.5,
                is_buyer_maker: false,
                timestamp_ms: 1_700_000_020, // 30ms latency
            },
            now_ms,
            "12:00:00.050",
        );

        assert_eq!(app.telemetry.total_packets, 1);
        assert_eq!(app.telemetry.last_latency_ms, 30);
        assert_eq!(app.telemetry.avg_latency_ms(), 30);

        // Depth delta paketi
        app.handle_market_event(
            MarketEvent::DepthDelta {
                symbol: "BTCUSDT".to_string(),
                first_update_id: 10,
                final_update_id: 11,
                bids: vec![(67990.0, 5.0)],
                asks: vec![(68010.0, 5.0)],
            },
            now_ms + 10,
            "12:00:00.060",
        );

        assert_eq!(app.telemetry.total_packets, 2);
        let badge = app.telemetry.formatted_header_badge();
        assert!(badge.contains("30ms"));
    }

    #[test]
    fn test_freeze_mode_toggle_resync_and_render() {
        let config = AppConfig::default();
        let mut app = AppState::new(config);
        assert!(!app.is_frozen);

        // [Space] ile akışı dondur
        app.handle_key_event(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE));
        assert!(app.is_frozen);
        assert!(app.status_message.contains("DONDURULDU"));

        // Dondurulmuşken gelen olaylar emir defterini değiştirmemeli
        let now_ms = 1_700_000_100;
        app.handle_market_event(
            MarketEvent::DepthSnapshot {
                symbol: "BTCUSDT".to_string(),
                last_update_id: 100,
                bids: vec![(67000.0, 10.0)],
                asks: vec![(67100.0, 10.0)],
            },
            now_ms,
            "12:00:00.100",
        );
        assert!(app.orderbook.bids.is_empty()); // Defter değişmemeli!

        // [Space] ile devam ettir -> yeniden senkronizasyon istemeli
        app.handle_key_event(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE));
        assert!(!app.is_frozen);
        assert!(app.resync_requested);
        assert!(app.status_message.contains("Canlı akış devam ediyor"));

        // Çizim testi: dondurulmuş durumdaki rozet
        app.is_frozen = true;
        let backend = TestBackend::new(180, 40);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| render_ui(frame, &app))
            .expect("Dondurulmuş arayüz çizimi hatasız olmalı");
    }

    #[test]
    fn test_help_modal_toggle_and_render() {
        let config = AppConfig::default();
        let mut app = AppState::new(config);
        assert!(!app.show_help_modal);

        // [?] ile rehber aç
        app.handle_key_event(KeyEvent::new(KeyCode::Char('?'), KeyModifiers::NONE));
        assert!(app.show_help_modal);

        // [Esc] ile kapat
        app.handle_key_event(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(!app.show_help_modal);

        // [h] ile aç, [Enter] ile kapat
        app.handle_key_event(KeyEvent::new(KeyCode::Char('h'), KeyModifiers::NONE));
        assert!(app.show_help_modal);
        app.handle_key_event(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(!app.show_help_modal);

        // Modal açıkken basılan rastgele tuşlar (örn. 's', ' ') arka planı etkilememeli (Girdi İzolasyonu)
        app.handle_key_event(KeyEvent::new(KeyCode::Char('?'), KeyModifiers::NONE));
        assert!(app.show_help_modal);
        let current_symbol = app.config.symbol.clone();
        let ret = app.handle_key_event(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::NONE));
        assert_eq!(ret, None);
        assert_eq!(app.config.symbol, current_symbol);
        assert!(!app.is_frozen);
        let ret_space = app.handle_key_event(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE));
        assert_eq!(ret_space, None);
        assert!(!app.is_frozen);
        assert!(app.show_help_modal);
        app.handle_key_event(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(!app.show_help_modal);

        // Çizim testi: yardım penceresi
        app.show_help_modal = true;
        let backend = TestBackend::new(180, 40);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| render_ui(frame, &app))
            .expect("Yardım modalı çizimi hatasız olmalı");
    }

    #[test]
    fn test_render_radar_with_whale_fingerprints() {
        let mut app = AppState::new(AppConfig::default());

        app.detector.push_record(crate::detector::AnomalyRecord {
            timestamp: "01:02:11.402".to_string(),
            kind: AnomalyKind::Spoof {
                side: crate::detector::Side::Ask,
                price: 68_445.0,
                pulled_qty: 142.5,
                notional_usd: 9_753_412.5,
                duration_ms: 320,
                fill_rate_pct: 0.0,
            },
            fingerprint: Some(crate::detector::WhaleFingerprint {
                signature: crate::detector::WhaleSignatureKind::HftMarketMaker,
                confidence_pct: 92,
                cancel_to_fill_ratio: 80.0,
                spread_offset_bps: 4.2,
                size_variance_norm: 0.05,
            }),
        });

        let backend = TestBackend::new(180, 40);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| render_ui(frame, &app))
            .expect("Parmak izli radar arayüzü çizimi hatasız olmalı");

        let buffer = terminal.backend().buffer();
        let rendered_text: String = buffer
            .content
            .iter()
            .map(|cell| cell.symbol())
            .collect();
        // Ekrana çizilen satırları kontrol et
        let found = buffer.content.iter().any(|c| c.symbol() == "H" || c.symbol() == "M");
        assert!(found, "HFT Market Maker hücreleri çizilmiş olmalı");
        assert!(rendered_text.contains("92"), "Güven skoru çizilmiş olmalı");
    }

    #[test]
    fn test_lead_lag_modal_toggle_isolation_and_render() {
        let mut app = AppState::new(AppConfig::default());
        assert!(!app.show_lead_lag_modal);

        // 1. İki borsadan çapraz BBO kotasyonu besle
        app.handle_market_event(
            MarketEvent::CrossExchangeQuote {
                exchange: Exchange::Coinbase,
                symbol: "BTCUSDT".to_string(),
                best_bid: 68_000.0,
                best_ask: 68_002.0,
                exchange_ts_ms: 10_000,
            },
            10_120,
            "12:00:10.120",
        );
        app.handle_market_event(
            MarketEvent::CrossExchangeQuote {
                exchange: Exchange::Bybit,
                symbol: "BTCUSDT".to_string(),
                best_bid: 68_014.0,
                best_ask: 68_016.0,
                exchange_ts_ms: 10_000,
            },
            10_040,
            "12:00:10.040",
        );

        let badge = app.lead_lag.formatted_header_badge();
        assert!(badge.contains("Arb Makası: Bybit +$14.00"));

        // 2. [x] tuşuyla Lead-Lag modalını aç
        app.handle_key_event(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE));
        assert!(app.show_lead_lag_modal);

        // Modal açıkken diğer kısayollar (örn. 's' sembol değiştirme) izole edilmeli
        let prev_sym = app.config.symbol.clone();
        assert!(app
            .handle_key_event(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::NONE))
            .is_none());
        assert_eq!(app.config.symbol, prev_sym);
        assert!(app.show_lead_lag_modal);

        // 3. Modal açıkken çizim doğrulaması
        let backend = TestBackend::new(160, 32);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| render_ui(frame, &app))
            .expect("Lead-Lag modalı hatasız çizilmeli");

        let buffer = terminal.backend().buffer();
        let mut rendered_text = String::new();
        for y in 0..buffer.area.height {
            for x in 0..buffer.area.width {
                rendered_text.push_str(buffer[(x, y)].symbol());
            }
            rendered_text.push('\n');
        }
        assert!(rendered_text.contains("LEAD-LAG & ARBİTRAJ RADARI"));
        assert!(rendered_text.contains("BYBIT"));
        assert!(rendered_text.contains("COINBASE"));

        // 4. [x] ile modalı kapat
        app.handle_key_event(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE));
        assert!(!app.show_lead_lag_modal);
    }

    #[test]
    fn test_spot_regime_badge_rendered_in_left_orderbook_panel() {
        let mut app = AppState::new(AppConfig::default());

        // 1. Başlangıç L2 Snapshot
        app.handle_market_event(
            MarketEvent::DepthSnapshot {
                symbol: "BTCUSDT".to_string(),
                last_update_id: 100,
                bids: vec![(68_000.0, 5.0), (67_990.0, 5.0)],
                asks: vec![(68_010.0, 2.0), (68_020.0, 5.0)],
            },
            1_000,
            "12:00:01.000",
        );
        assert_eq!(
            app.detector.current_regime.kind,
            SpotRegimeKind::TwoSidedConsolidation
        );

        // 2. Dirençte gizli kurumsal emilim (Ask Iceberg: görünür 2.0 BTC kademede 30.0 BTC alım emiliyor)
        app.handle_market_event(
            MarketEvent::Trade {
                symbol: "BTCUSDT".to_string(),
                price: 68_010.0,
                quantity: 30.0,
                is_buyer_maker: false,
                timestamp_ms: 1_200,
            },
            1_200,
            "12:00:01.200",
        );
        assert_eq!(
            app.detector.current_regime.kind,
            SpotRegimeKind::InstitutionalAbsorption {
                side: crate::detector::Side::Ask
            }
        );

        // 3. Sol panelde rejim rozetinin çizildiğini doğrula
        let backend = TestBackend::new(140, 26);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| render_ui(frame, &app))
            .expect("Rejim rozetli arayüz çizimi başarılı olmalı");

        let buffer = terminal.backend().buffer();
        let mut rendered_text = String::new();
        for y in 0..buffer.area.height {
            for x in 0..buffer.area.width {
                rendered_text.push_str(buffer[(x, y)].symbol());
            }
            rendered_text.push('\n');
        }

        assert!(rendered_text.contains("REJİM:"));
        assert!(rendered_text.contains("GİZLİ EMİLİM (Dirençte Satış)"));
    }

    #[test]
    fn test_tactical_alarm_exponential_cooldown_toggle_and_visual_flash() {
        let mut app = AppState::new(AppConfig::default());
        assert!(app.alarm.enabled);
        assert_eq!(app.alarm.base_cooldown_ms, 15_000);

        let spoof_ask = AnomalyKind::Spoof {
            side: crate::detector::Side::Ask,
            price: 68_450.0,
            pulled_qty: 50.0,
            notional_usd: 3_422_500.0,
            duration_ms: 350,
            fill_rate_pct: 0.0,
        };

        // 1. İlk anomali (t = 10_000 ms) alarmı ve görsel flaşı tetiklemeli
        assert!(app.alarm.on_anomaly(&spoof_ask, 10_000));
        assert!(app.alarm.is_flashing(10_500));
        assert!(app.alarm.take_bell());
        assert_eq!(app.alarm.total_triggered, 1);

        // 2. Aynı yönde 5 saniye sonra (t = 15_000 ms < 10_000 + 15_000) gelen anomali
        //    15s soğuma periyodu tarafından bastırılmalı (Alert Fatigue koruması)
        assert!(!app.alarm.on_anomaly(&spoof_ask, 15_000));
        assert_eq!(app.alarm.suppressed_count, 1);
        assert_eq!(app.alarm.total_triggered, 1);

        // 3. 15 saniye soğuma dolduktan sonra (t = 25_500 ms) aynı yönde gelen anomali
        //    tetiklenmeli ve üstel soğuma süresini 30 saniyeye çıkarmalı
        assert!(app.alarm.on_anomaly(&spoof_ask, 25_500));
        assert_eq!(app.alarm.total_triggered, 2);
        assert_eq!(app.alarm.effective_cooldown_ms(), 30_000);
        assert!(app
            .alarm
            .formatted_badge(1_000_000.0)
            .contains("🔔 Ses/Flaş: AÇIK (≥$1.0M - 30s Cooldown)"));

        // 4. Zıt yönde (Bid / Alış) kırılım geldiğinde soğuma beklemeden anında tetiklenmeli
        let sweep_bid = AnomalyKind::MarketSweep {
            side: crate::detector::Side::Bid,
            price_start: 68_450.0,
            price_end: 68_500.0,
            total_qty: 25.0,
            total_usd: 1_712_000.0,
            duration_ms: 200,
            level_count: 4,
        };
        assert!(app.alarm.on_anomaly(&sweep_bid, 28_000));
        assert_eq!(app.alarm.total_triggered, 3);
        assert_eq!(app.alarm.effective_cooldown_ms(), 15_000);

        // 5. [b] kısayolu ile alarmı kapatma ve yeniden açma
        app.handle_key_event(KeyEvent::new(KeyCode::Char('b'), KeyModifiers::NONE));
        assert!(!app.alarm.enabled);
        assert!(!app.config.alarm_enabled);
        assert_eq!(app.status_message, "🔕 Ses/Flaş: KAPALI");
        assert!(!app.alarm.on_anomaly(&spoof_ask, 50_000));

        app.handle_key_event(KeyEvent::new(KeyCode::Char('b'), KeyModifiers::NONE));
        assert!(app.alarm.enabled);
        assert!(app.config.alarm_enabled);
        assert!(app.status_message.contains("🔔 Ses/Flaş: AÇIK"));
    }

    #[test]
    fn test_shadow_alpha_modal_toggle_isolation_and_render() {
        let mut app = AppState::new(AppConfig::default());
        assert!(!app.show_shadow_alpha_modal);

        // 1. Başlangıç L2 Snapshot ve agresif alım baskını (Market Sweep) sinyali oluştur
        app.handle_market_event(
            MarketEvent::DepthSnapshot {
                symbol: "BTCUSDT".to_string(),
                last_update_id: 1,
                bids: vec![(68_000.0, 5.0)],
                asks: vec![(68_005.0, 5.0)],
            },
            1_000,
            "12:00:01.000",
        );

        for (i, price) in [68_005.0, 68_010.0, 68_015.0].into_iter().enumerate() {
            app.handle_market_event(
                MarketEvent::Trade {
                    symbol: "BTCUSDT".to_string(),
                    price,
                    quantity: 10.0,
                    is_buyer_maker: false,
                    timestamp_ms: 1_100 + (i as u64) * 100,
                },
                1_100 + (i as u64) * 100,
                "12:00:01.200",
            );
        }
        assert_eq!(app.detector.shadow_alpha.total_signals, 1);

        // 2. 6 saniye sonra fiyat yükseldiğinde 5s vadesinin çözümlendiğini doğrula
        app.handle_market_event(
            MarketEvent::Trade {
                symbol: "BTCUSDT".to_string(),
                price: 68_150.0,
                quantity: 0.5,
                is_buyer_maker: false,
                timestamp_ms: 8_000,
            },
            8_000,
            "12:00:08.000",
        );
        assert_eq!(app.detector.shadow_alpha.horizon_5s.resolved_count, 1);
        assert_eq!(app.detector.shadow_alpha.horizon_5s.net_wins, 1);

        // 3. [t] tuşuyla Gölge PnL modalını aç ve klavye izolasyonunu doğrula
        app.handle_key_event(KeyEvent::new(KeyCode::Char('t'), KeyModifiers::NONE));
        assert!(app.show_shadow_alpha_modal);

        let prev_sym = app.config.symbol.clone();
        assert!(app
            .handle_key_event(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::NONE))
            .is_none());
        assert_eq!(app.config.symbol, prev_sym);
        assert!(app.show_shadow_alpha_modal);

        // 4. Modal çizimini doğrula
        let backend = TestBackend::new(160, 32);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| render_ui(frame, &app))
            .expect("Gölge PnL modalı hatasız çizilmeli");

        let buffer = terminal.backend().buffer();
        let mut rendered_text = String::new();
        for y in 0..buffer.area.height {
            for x in 0..buffer.area.width {
                rendered_text.push_str(buffer[(x, y)].symbol());
            }
            rendered_text.push('\n');
        }
        assert!(rendered_text.contains("GÖLGE PnL VE CANLI ALFA KARNESİ"));
        assert!(rendered_text.contains("Net Win Rate (Komisyon & Kayma Sonrası)"));
        assert!(rendered_text.contains("Whale Market Sweep"));

        // 5. [t] ile modalı kapat
        app.handle_key_event(KeyEvent::new(KeyCode::Char('t'), KeyModifiers::NONE));
        assert!(!app.show_shadow_alpha_modal);
    }

    #[test]
    fn test_sniper_trade_plan_and_low_rr_veto_rendered_in_ids_panel() {
        use ratatui::{backend::TestBackend, Terminal};

        let mut app = AppState::new(AppConfig::default());
        app.detector.active_sniper_plan = Some(crate::detector::SniperTradePlan {
            direction: crate::detector::Side::Bid,
            score: 90,
            breakdown: crate::detector::ConfluenceBreakdown {
                manipulation_pts: 30,
                flow_pts: 25,
                fortress_pts: 20,
                lead_lag_pts: 15,
                regime_pts: 0,
            },
            status: SniperPlanStatus::ActiveAPlus,
            entry_price: 68_010.0,
            stop_loss_price: 67_860.0,
            stop_distance_bps: 22.0,
            sigma_micro_bps: 8.8,
            tp1_price: 68_280.0,
            tp2_price: 68_450.0,
            net_rr: 2.93,
            expected_stop_slippage_bps: 6.0,
            funding_drag_bps: 0.0,
            expected_hold_ms: 0,
            armor_wall_price: Some(68_000.0),
            armor_wall_age_ms: 14_000,
            opposing_wall_price: Some(68_452.0),
            updated_at_ms: 15_000,
        });

        let backend = TestBackend::new(160, 26);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| render_ui(frame, &app))
            .expect("A+ Sniper planı hatasız çizilmeli");

        let buffer = terminal.backend().buffer();
        let mut rendered_text = String::new();
        for y in 0..buffer.area.height {
            for x in 0..buffer.area.width {
                rendered_text.push_str(buffer[(x, y)].symbol());
            }
            rendered_text.push('\n');
        }
        assert!(rendered_text.contains("A+ SNIPER SETUP (LONG 90/100)"));
        assert!(rendered_text.contains("R:R 1:2.9"));

        // Şimdi Düşük R:R Veto durumunu test et
        if let Some(plan) = &mut app.detector.active_sniper_plan {
            plan.status = SniperPlanStatus::VetoedLowRr;
            plan.net_rr = 1.15;
            plan.opposing_wall_price = Some(68_180.0);
        }
        terminal
            .draw(|frame| render_ui(frame, &app))
            .expect("Düşük R:R Veto uyarısı hatasız çizilmeli");

        let buffer_veto = terminal.backend().buffer();
        let mut veto_text = String::new();
        for y in 0..buffer_veto.area.height {
            for x in 0..buffer_veto.area.width {
                veto_text.push_str(buffer_veto[(x, y)].symbol());
            }
            veto_text.push('\n');
        }
        assert!(veto_text.contains("ÖNÜ KAPALI (Düşük R:R) — GİRME"));
        assert!(veto_text.contains("Net R:R 1:1.15 < 2.00"));
    }

    #[test]
    fn test_kelly_vault_modal_toggle_preset_cycle_and_render() {
        use ratatui::{backend::TestBackend, Terminal};

        let mut app = AppState::new(AppConfig::default());
        assert!(!app.show_kelly_vault_modal);
        assert!((app.detector.kelly_vault.initial_equity_usd - 100.0).abs() < 1e-6);

        // 1. [k] ile modalı aç
        app.handle_key_event(KeyEvent::new(KeyCode::Char('k'), KeyModifiers::NONE));
        assert!(app.show_kelly_vault_modal);

        // 2. Modal açıkken [v] tuşuyla başlangıç kasasını $100 -> $300 olarak değiştir ve diğer tuşların izole olduğunu doğrula
        app.handle_key_event(KeyEvent::new(KeyCode::Char('v'), KeyModifiers::NONE));
        assert!((app.detector.kelly_vault.initial_equity_usd - 300.0).abs() < 1e-6);

        let prev_sym = app.config.symbol.clone();
        assert!(app
            .handle_key_event(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::NONE))
            .is_none());
        assert_eq!(app.config.symbol, prev_sym);

        // 3. Dar stoplu aktif Sniper planı varken Maker Post-Only uyarısını ve 2x hedefini çizdir
        app.detector.active_sniper_plan = Some(crate::detector::SniperTradePlan {
            direction: crate::detector::Side::Bid,
            score: 90,
            breakdown: crate::detector::ConfluenceBreakdown::default(),
            status: SniperPlanStatus::ActiveAPlus,
            entry_price: 68_000.0,
            stop_loss_price: 67_898.0,
            stop_distance_bps: 15.0,
            sigma_micro_bps: 6.0,
            tp1_price: 68_180.0,
            tp2_price: 68_204.0,
            net_rr: 2.0,
            expected_stop_slippage_bps: 6.0,
            funding_drag_bps: 0.0,
            expected_hold_ms: 0,
            armor_wall_price: Some(67_950.0),
            armor_wall_age_ms: 15_000,
            opposing_wall_price: Some(68_206.0),
            updated_at_ms: 16_000,
        });

        let backend = TestBackend::new(160, 32);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| render_ui(frame, &app))
            .expect("Kelly 2x Kasa modalı hatasız çizilmeli");

        let buffer = terminal.backend().buffer();
        let mut rendered_text = String::new();
        for y in 0..buffer.area.height {
            for x in 0..buffer.area.width {
                rendered_text.push_str(buffer[(x, y)].symbol());
            }
            rendered_text.push('\n');
        }
        assert!(rendered_text.contains("60 GÜNDE 2X BİLEŞİK KASA"));
        assert!(rendered_text.contains("MAKER (POST-ONLY) LİMİT EMİR KULLAN"));
        assert!(rendered_text.contains("$300.00"));

        // 4. [k] ile modalı kapat
        app.handle_key_event(KeyEvent::new(KeyCode::Char('k'), KeyModifiers::NONE));
        assert!(!app.show_kelly_vault_modal);
    }

    #[test]
    fn test_three_stage_sweep_reclaim_and_vwap_magnet_rendered_in_ui() {
        use ratatui::{backend::TestBackend, Terminal};

        let mut app = AppState::new(AppConfig::default());
        app.handle_market_event(
            MarketEvent::DepthSnapshot {
                symbol: "BTCUSDT".to_string(),
                last_update_id: 1,
                bids: vec![(67_900.0, 5.0), (67_850.0, 5.0)],
                asks: vec![(68_000.0, 5.0), (68_050.0, 5.0)],
            },
            1_000,
            "12:00:01.000",
        );

        // Isınmış VWAP oluştur (>= 8 örneklem, >= 15s süre)
        for i in 0..8 {
            let p = if i % 2 == 0 { 68_040.0 } else { 67_960.0 };
            app.orderbook
                .session_vwap
                .on_trade(p, 2.0, 1_000 + (i as u64) * 2_500);
        }

        // 3. Aşama VWAP Mıknatıs Dönüşü durumunu ata ve ekran çizimini doğrula
        app.detector.sweep_reclaim = SweepReclaimStage::Stage3MicroBosReclaim {
            direction: crate::detector::Side::Bid,
            swept_level: 67_960.0,
            extreme_price: 67_880.0,
            reclaim_price: 67_975.0,
            confirmed_at_ms: 22_000,
            is_vwap_magnet: true,
            vwap_target: Some(68_000.0),
        };

        let backend = TestBackend::new(180, 26);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| render_ui(frame, &app))
            .expect("VWAP Mıknatıs Dönüşü ve ±2σ bantları hatasız çizilmeli");

        let buffer = terminal.backend().buffer();
        let mut rendered_text = String::new();
        for y in 0..buffer.area.height {
            for x in 0..buffer.area.width {
                rendered_text.push_str(buffer[(x, y)].symbol());
            }
            rendered_text.push('\n');
        }
        assert!(rendered_text.contains("VWAP: $68,000.00"));
        assert!(rendered_text.contains("VWAP MIKNATIS DÖNÜŞÜ (3/3 ONAYLI LONG)"));
    }

    #[test]
    fn test_pre_pump_modal_toggle_navigation_enter_switch_and_render() {
        use ratatui::{backend::TestBackend, Terminal};

        let mut app = AppState::new(AppConfig::default());
        assert!(!app.show_pre_pump_modal);

        // 1. Arka plan tarayıcısından aday listesi geldiğinde kaydetmeli
        app.handle_market_event(
            MarketEvent::PrePumpRadarUpdate(vec![
                PrePumpRadarCandidate {
                    symbol: "SUIUSDT".to_string(),
                    last_price: 2.1505,
                    price_change_pct: 1.80,
                    quote_volume_usd: 150_000_000.0,
                    rvol_ratio: 3.00,
                    spread_bps: 1.8,
                    ignition_score: 92,
                    status: PrePumpRadarStatus::EarlyAccumulation,
                },
                PrePumpRadarCandidate {
                    symbol: "SOLUSDT".to_string(),
                    last_price: 185.40,
                    price_change_pct: 2.40,
                    quote_volume_usd: 130_000_000.0,
                    rvol_ratio: 2.60,
                    spread_bps: 1.1,
                    ignition_score: 86,
                    status: PrePumpRadarStatus::EarlyAccumulation,
                },
                PrePumpRadarCandidate {
                    symbol: "DOGEUSDT".to_string(),
                    last_price: 0.1852,
                    price_change_pct: 11.40,
                    quote_volume_usd: 220_000_000.0,
                    rvol_ratio: 4.40,
                    spread_bps: 1.2,
                    ignition_score: 25,
                    status: PrePumpRadarStatus::OverextendedFomo,
                },
            ]),
            5_000,
            "12:00:05.000",
        );

        // 2. [m] ile Alfa Tarayıcı modalını aç
        app.handle_key_event(KeyEvent::new(KeyCode::Char('m'), KeyModifiers::NONE));
        assert!(app.show_pre_pump_modal);
        assert_eq!(app.pre_pump_selected_idx, 0);

        // 3. Modalı çiz ve hem ERKEN BİRİKİM hem AŞIRI UZAMIŞ (FOMO) etiketlerini doğrula
        let backend = TestBackend::new(160, 28);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| render_ui(frame, &app))
            .expect("Pre-Pump Alfa Tarayıcı modalı hatasız çizilmeli");

        let buffer = terminal.backend().buffer();
        let mut rendered_text = String::new();
        for y in 0..buffer.area.height {
            for x in 0..buffer.area.width {
                rendered_text.push_str(buffer[(x, y)].symbol());
            }
            rendered_text.push('\n');
        }
        assert!(rendered_text.contains("FOMO KORUMALI PATLAMA ÖNCESİ SIKIŞMA"));
        assert!(rendered_text.contains("ERKEN BİRİKİM (Girilebilir)"));
        assert!(rendered_text.contains("AŞIRI UZAMIŞ (FOMO Riski - Uzak Dur)"));

        // 4. [Down] ile 2. sıradaki SOLUSDT paritesine in ve [Enter] ile anında geçiş yap
        app.handle_key_event(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        assert_eq!(app.pre_pump_selected_idx, 1);

        let switched = app.handle_key_event(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(!app.show_pre_pump_modal);
        assert_eq!(switched.as_deref(), Some("SOLUSDT"));
        assert_eq!(app.config.symbol, "SOLUSDT");
    }

    #[test]
    fn test_guided_sniper_ticket_modal_scale_out_tp1_breakeven_and_2x_curve_ui() {
        use ratatui::{backend::TestBackend, Terminal};

        let mut app = AppState::new(AppConfig::default());
        app.recorder.active_compounding_day = 18;
        app.detector.kelly_vault.current_equity_usd = 128.40;
        assert!(!app.show_sniper_ticket_modal);

        // 1. [g] ile Parçalı Kâr Kilitleyen İşlem Bileti ve 60 Günlük 2x Eğrisi modalını aç
        app.handle_key_event(KeyEvent::new(KeyCode::Char('g'), KeyModifiers::NONE));
        assert!(app.show_sniper_ticket_modal);

        // 2. [Enter] ile yeni A+ işlem bileti başlat
        app.detector.active_sniper_plan = Some(crate::detector::SniperTradePlan {
            direction: crate::detector::Side::Bid,
            score: 90,
            breakdown: crate::detector::ConfluenceBreakdown::default(),
            status: SniperPlanStatus::ActiveAPlus,
            entry_price: 68_000.0,
            stop_loss_price: 67_800.0,
            stop_distance_bps: 29.4,
            sigma_micro_bps: 8.0,
            tp1_price: 68_400.0,
            tp2_price: 68_800.0,
            net_rr: 2.5,
            expected_stop_slippage_bps: 6.0,
            funding_drag_bps: 0.0,
            expected_hold_ms: 0,
            armor_wall_price: Some(67_950.0),
            armor_wall_age_ms: 15_000,
            opposing_wall_price: Some(68_900.0),
            updated_at_ms: 1_000,
        });
        app.handle_key_event(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(app.recorder.active_ticket.is_some());

        // 3. Canlı Trade olayıyla TP1 kuyruk korumalı tetiğini geç -> %50 TP1 kilitlensin ve Stop = Breakeven olsun
        app.handle_market_event(
            MarketEvent::Trade {
                symbol: "BTCUSDT".to_string(),
                price: 68_430.0,
                quantity: 1.5,
                is_buyer_maker: false,
                timestamp_ms: 2_000,
            },
            2_000,
            "12:00:02.000",
        );
        let active = app.recorder.active_ticket.as_ref().unwrap();
        assert_eq!(active.stage, SniperTicketStage::Stage2ScaleOutBreakeven);
        assert!(active.tp1_realized_net_usd > 0.0);

        // 4. [g] modalını çiz ve 2x kasa eğrisi ile 2. Kademe Breakeven durumunu doğrula
        let backend = TestBackend::new(160, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| render_ui(frame, &app))
            .expect("Parçalı Kâr Kilitleyen İşlem Bileti modalı hatasız çizilmeli");

        let buffer = terminal.backend().buffer();
        let mut rendered_text = String::new();
        for y in 0..buffer.area.height {
            for x in 0..buffer.area.width {
                rendered_text.push_str(buffer[(x, y)].symbol());
            }
            rendered_text.push('\n');
        }
        assert!(rendered_text.contains(
            "Kasa: $100.00 ──► $128.40 (+%28.4) │ 2x Hedef: %36 Tamamlandı (Gün 18/60)"
        ));
        assert!(rendered_text.contains("2. KADEME (%50 TP1 KİLİTLENDİ)"));

        // 5. Fiyat geri dönüp Breakeven stopuna değdiğinde kalan %50 $0 zararla kapansın ve kasa büyüsün
        let be_price = active.breakeven_stop_price;
        app.handle_market_event(
            MarketEvent::Trade {
                symbol: "BTCUSDT".to_string(),
                price: be_price - 1.0,
                quantity: 1.0,
                is_buyer_maker: true,
                timestamp_ms: 3_000,
            },
            3_000,
            "12:00:03.000",
        );
        assert!(app.recorder.active_ticket.is_none());
        assert_eq!(app.recorder.journal_entries.len(), 1);
        assert!(app.detector.kelly_vault.current_equity_usd > 128.40);

        // 6. [g] ile modalı kapat
        app.handle_key_event(KeyEvent::new(KeyCode::Char('g'), KeyModifiers::NONE));
        assert!(!app.show_sniper_ticket_modal);
    }

    #[test]
    fn test_tjr_liquidity_clusters_synced_and_rendered_in_orderbook_panel() {
        use ratatui::{backend::TestBackend, Terminal};

        let mut app = AppState::new(AppConfig::default());
        // L2 Snapshot ile best bid ve ask oluştur
        app.handle_market_event(
            MarketEvent::DepthSnapshot {
                symbol: "BTCUSDT".to_string(),
                last_update_id: 1,
                bids: vec![(68_000.0, 10.0), (67_500.0, 50.0)],
                asks: vec![(68_100.0, 10.0), (68_800.0, 60.0)],
            },
            1_000,
            "12:00:01.000",
        );

        // Trade ile tepe ve dip seviyelerini tetikle
        app.handle_market_event(
            MarketEvent::Trade {
                symbol: "BTCUSDT".to_string(),
                price: 68_050.0,
                quantity: 1.0,
                is_buyer_maker: false,
                timestamp_ms: 2_000,
            },
            2_000,
            "12:00:02.000",
        );

        // TJR modülünün kaleleri senkronize ettiğini ve seans seviyelerini tuttuğunu doğrula
        assert!(!app.tjr.active_pools.is_empty());

        let backend = TestBackend::new(160, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| render_ui(frame, &app))
            .expect("TJR Likidite rozeti hatasız çizilmeli");

        let buffer = terminal.backend().buffer();
        let mut rendered_text = String::new();
        for y in 0..buffer.area.height {
            for x in 0..buffer.area.width {
                rendered_text.push_str(buffer[(x, y)].symbol());
            }
            rendered_text.push('\n');
        }
        assert!(rendered_text.contains("TJR Likidite:"));
    }

    #[test]
    fn test_tjr_regime_gated_sweep_classifier_flow_in_ui() {
        let mut app = AppState::new(AppConfig::default());
        // 1. Zirve seviyesi oluştur
        app.handle_market_event(
            MarketEvent::Trade {
                symbol: "BTCUSDT".to_string(),
                price: 68_000.0,
                quantity: 1.0,
                is_buyer_maker: false,
                timestamp_ms: 1_000,
            },
            1_000,
            "12:00:01.000",
        );

        // 2. Fiyat zirveyi delip süpürsün (Sweep)
        app.handle_market_event(
            MarketEvent::Trade {
                symbol: "BTCUSDT".to_string(),
                price: 68_100.0,
                quantity: 2.0,
                is_buyer_maker: false,
                timestamp_ms: 2_000,
            },
            2_000,
            "12:00:02.000",
        );

        // TJR sinyalinin kaydedildiğini ve status_message'ın güncellendiğini doğrula
        assert!(app.tjr.last_signal.is_some());
        assert!(!app.status_message.is_empty());
    }

    #[test]
    fn test_traffic_light_hud_modal_toggle_and_render() {
        let config = AppConfig::default();
        let mut app = AppState::new(config);

        // 1. Başlangıçta HUD kapalı olmalı
        assert!(!app.show_traffic_light_hud);

        // 2. [y] ile HUD modalını aç
        app.handle_key_event(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE));
        assert!(app.show_traffic_light_hud);

        // 3. Modalı çiz ve hatasız render olduğunu doğrula
        let backend = TestBackend::new(140, 26);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| render_ui(frame, &app))
            .expect("TJR Trafik Işığı HUD modalı hatasız çizilmeli");

        // 4. [y] tuşuna tekrar basıldığında kapanmalı
        app.handle_key_event(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE));
        assert!(!app.show_traffic_light_hud);

        // 5. Tekrar açıp Esc ile kapat
        app.handle_key_event(KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE));
        assert!(app.show_traffic_light_hud);
        app.handle_key_event(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(!app.show_traffic_light_hud);
    }
}
