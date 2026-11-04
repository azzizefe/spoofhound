use std::{
    fs::{self, OpenOptions},
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::detector::{
    format_usd_compact, AnomalyKind, AnomalyRecord, CascadeSlippageMultiplier,
    KellyCompoundingVault, ShadowOutcome, ShadowSignalCategory, Side, SniperTradePlan,
    WhaleFingerprint,
};
use crate::orderbook::PriceLevel;

/// Varsayılan CSV anomali kayıt dosyası yolu.
pub const DEFAULT_CSV_LOG_PATH: &str = "logs/anomalies.csv";

/// Varsayılan JSONL (Replay) anomali kayıt dosyası yolu.
pub const DEFAULT_JSONL_LOG_PATH: &str = "logs/anomalies.jsonl";

/// Faz 25: Varsayılan 60 günlük 2x bileşik kasa ve işlem bileti günlüğü CSV yolu.
pub const DEFAULT_COMPOUNDING_JOURNAL_PATH: &str = "logs/compounding_journal.csv";

/// CSV dosyası başlık satırı.
const CSV_HEADER: &str = "timestamp,exchange,symbol,anomaly_type,side,price,primary_qty,secondary_qty,notional_usd,duration_ms,fill_rate_pct,headline,signature,confidence_pct\n";

/// Faz 25: 60 günlük 2x bileşik büyüme günlüğü (`compounding_journal.csv`) başlık satırı.
const COMPOUNDING_JOURNAL_HEADER: &str = "timestamp,day,exchange,symbol,direction,entry_price,initial_stop,tp1_price,tp2_price,close_reason,position_size_usd,tp1_locked_net_usd,tp2_net_usd,total_net_pnl_usd,equity_before_usd,equity_after_usd,growth_pct,progress_2x_pct\n";

/// Gölge PnL sinyal sonuçları günlüğü: her satır, vadeleri dolmuş tek bir sinyaldir.
pub const DEFAULT_SHADOW_OUTCOMES_PATH: &str = "logs/shadow_outcomes.csv";

/// `shadow_outcomes.csv` başlık satırı. `gross_*` = fiyat getirisi, `net_*` = komisyon + kayma düşülmüş getiri (bps).
const SHADOW_OUTCOMES_HEADER: &str = "logged_at,entry_ms,exchange,symbol,signal,direction,entry_price,friction_bps,gross_5s_bps,net_5s_bps,gross_30s_bps,net_30s_bps,gross_60s_bps,net_60s_bps\n";

/// Bir gölge sinyal sonucunu `shadow_outcomes.csv` satırına çevirir.
pub fn shadow_outcome_csv_row(
    logged_at: &str,
    exchange: &str,
    symbol: &str,
    outcome: &ShadowOutcome,
) -> String {
    let signal = match outcome.category {
        ShadowSignalCategory::Spoof => "SPOOF",
        ShadowSignalCategory::Iceberg => "ICEBERG",
        ShadowSignalCategory::MarketSweep => "MARKET_SWEEP",
        ShadowSignalCategory::ObiShift => "OBI_SHIFT",
    };
    let direction = if outcome.direction >= 0 { "LONG" } else { "SHORT" };
    let f = outcome.friction_bps;
    format!(
        "{},{},{},{},{},{},{:.6},{:.2},{:.2},{:.2},{:.2},{:.2},{:.2},{:.2}\n",
        logged_at.replace(',', " "),
        outcome.entry_ms,
        exchange,
        symbol,
        signal,
        direction,
        outcome.entry_price,
        f,
        outcome.net_5s_bps + f,
        outcome.net_5s_bps,
        outcome.net_30s_bps + f,
        outcome.net_30s_bps,
        outcome.net_60s_bps + f,
        outcome.net_60s_bps,
    )
}

/// Faz 25: Parçalı Kâr Kilitleyen (`%50 TP1 + Breakeven`) İşlem Biletinin yaşam döngüsü aşaması (`[g]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SniperTicketStage {
    /// Faz 31: Limit emir tahtaya iletildi, L2 FIFO kuyruğunda önündeki hacmin erimesi bekleniyor.
    PendingLimitQueue,
    /// 1. Kademe: Pozisyonun `%100`'ü açık, `TP1` (`1.5R - 2.0R`) kuyruk korumalı dolumu bekleniyor.
    Stage1FullPosition,
    /// 2. Kademe: `TP1`'de `%50` net kâr cebimize kilitlendi; kalan `%50`'nin stopu `Giriş + Komisyon (Tam Risk-Free Breakeven)` noktasına çekildi!
    Stage2ScaleOutBreakeven,
    /// Pozisyon tamamen kapatıldı ve bileşik kasa günlüğüne işlendi.
    Closed,
}

impl SniperTicketStage {
    pub fn label_tr(&self) -> &'static str {
        match self {
            SniperTicketStage::PendingLimitQueue => {
                "⏳ L2 KUYRUKTA BEKLİYOR — Önündeki Hacmin Erimesi Bekleniyor"
            }
            SniperTicketStage::Stage1FullPosition => {
                "1. KADEME (%100 AÇIK) — TP1 (%50 Kâr Kilidi) Bekleniyor"
            }
            SniperTicketStage::Stage2ScaleOutBreakeven => {
                "🔥 2. KADEME (%50 TP1 KİLİTLENDİ) — Kalan %50 Risk-Free Breakeven Stopta!"
            }
            SniperTicketStage::Closed => "✅ KAPANDI (Bileşik Kasaya İşlendi)",
        }
    }
}

/// Faz 25: İşlem biletinin kapanış nedeni.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TicketCloseReason {
    /// Hem `%50 TP1` hem de kalan `%50 TP2` tam hedeften kârla kapandı (`3.0R+`).
    Tp2FullTargetHit,
    /// `%50 TP1` net kârla kilitlendikten sonra fiyat geri döndü ve kalan `%50` `Giriş+Komisyon` (Breakeven) stopundan `$0` zararla korundu!
    Tp1LockedThenBreakevenStop,
    /// `TP1` görülmeden doğrudan ilk Stop-Loss seviyesinde kapandı.
    InitialStopLossHit,
    /// Kullanıcı tarafından `[g]` ekranından manuel kapatıldı.
    ManualClose,
    /// Faz 31: Limit emir kuyrukta beklerken fiyat dolmadan sekti (>= 8.0 bps); kaçan fırsat olarak kapatıldı (FOMO veto).
    UnfilledMissedMove,
    /// Faz 31: Dolum sonrası 500 ms içinde tahta desteği %70+ çöktü; aleyhte seçilim tahliyesiyle başabaşta çıkıldı.
    /// Faz 31.2: Dolum sonrası 500 ms içinde tahta desteği %70+ çöktü; başabaş tahliyesi
    AdverseSelectionEvacuation,
    /// Faz 35.1: Kademede bekleyen hacmin %70+'ı trade olmadan iptalle buharlaştı (Spoof Tuzağı Vetosu)
    PhantomLiquiditySpoofPull,
    /// Faz 35.2: Emir dolduktan hemen sonra tahta çöktü; başabaş beklemek yerine acil IOC ile çıkıldı
    MicroInventoryPanicBleed,
}

impl TicketCloseReason {
    pub fn as_str(&self) -> &'static str {
        match self {
            TicketCloseReason::Tp2FullTargetHit => "TP1_AND_TP2_FULL_WIN",
            TicketCloseReason::Tp1LockedThenBreakevenStop => "TP1_LOCKED_BREAKEVEN_SAVED",
            TicketCloseReason::InitialStopLossHit => "INITIAL_STOP_LOSS",
            TicketCloseReason::ManualClose => "MANUAL_CLOSE",
            TicketCloseReason::UnfilledMissedMove => "UNFILLED_MISSED_MOVE",
            TicketCloseReason::AdverseSelectionEvacuation => "ADVERSE_SELECTION_EVACUATION",
            TicketCloseReason::PhantomLiquiditySpoofPull => "PHANTOM_LIQUIDITY_SPOOF_PULL",
            TicketCloseReason::MicroInventoryPanicBleed => "MICRO_INVENTORY_PANIC_BLEED",
        }
    }

    pub fn label_tr(&self) -> &'static str {
        match self {
            TicketCloseReason::Tp2FullTargetHit => "🎯 TP1 (%50) + TP2 (%50) TAM HEDEF",
            TicketCloseReason::Tp1LockedThenBreakevenStop => {
                "🛡️ %50 TP1 KÂRI KORUNDU (Kalan %50 Breakeven Stop)"
            }
            TicketCloseReason::InitialStopLossHit => "🛑 İLK STOP-LOSS (Kontrollü Risk)",
            TicketCloseReason::ManualClose => "✋ MANUEL KAPANIŞ",
            TicketCloseReason::UnfilledMissedMove => "🚫 DOLMADI (Fırsat Kaçtı / FOMO Veto)",
            TicketCloseReason::AdverseSelectionEvacuation => {
                "🛡️ ALK TAHLİYESİ (500ms Tahta Çöküşü / Breakeven)"
            }
            TicketCloseReason::PhantomLiquiditySpoofPull => {
                "👻 HAYALET LİKİDİTE VETOSU (Spoof Çekilmesi / İptal Oranı >= %70)"
            }
            TicketCloseReason::MicroInventoryPanicBleed => {
                "🚨 MİKRO-ENVANTER ACİL BOŞALTMA (500ms Tahta Çöküşü / IOC Kayma)"
            }
        }
    }
}

/// Faz 31: L2 Limit emrin FIFO kuyruk durumu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum QueueOrderStatus {
    /// Limit emir sırada bekliyor; önündeki hacim henüz erimedi.
    PendingInQueue,
    /// Önündeki kuyruk hacmi agresif işlemlerle tamamen eritildi ve emir doldu.
    Filled,
    /// Emir dolmadan fiyat kademeden >= 8.0 bps sekti; emir iptal edildi (FOMO kovalama vetosu).
    UnfilledMissedMove,
    /// Dolum sonrası 500 ms içinde destek derinliği %70+ çöktü; başabaşta tahliye edildi.
    EvacuatedAdverseSelection,
    /// Faz 35.1: Seviyedeki derinlik %70+ oranında trade olmadan pasif iptalle buharlaştı (Spoof Vetosu).
    PhantomCancellationVeto,
    /// Faz 35.2: Dolum sonrası derinlik çöküşünde acil IOC piyasa emriyle boşaltma tetiklendi.
    PanicBleedIoc,
}

impl QueueOrderStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            QueueOrderStatus::PendingInQueue => "PENDING_IN_QUEUE",
            QueueOrderStatus::Filled => "FILLED",
            QueueOrderStatus::UnfilledMissedMove => "UNFILLED_MISSED_MOVE",
            QueueOrderStatus::EvacuatedAdverseSelection => "EVACUATED_ADVERSE_SELECTION",
            QueueOrderStatus::PhantomCancellationVeto => "PHANTOM_CANCELLATION_VETO",
            QueueOrderStatus::PanicBleedIoc => "PANIC_BLEED_IOC",
        }
    }
}

/// Faz 31 & Faz 35: L2 FIFO Kuyruk Takip Simülatörü, Hayalet Likidite Filtresi ve Mikro-Envanter Tahliye Kalkanı.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QueuePositionTracker {
    pub direction: Side,
    pub entry_price: f64,
    pub initial_queue_ahead_usd: f64,
    pub remaining_queue_ahead_usd: f64,
    pub status: QueueOrderStatus,
    pub placed_at_ms: u64,
    pub fill_timestamp_ms: Option<u64>,
    pub initial_support_depth_usd: f64,
    pub bounce_threshold_bps: f64,
    pub adverse_window_ms: u64,
    pub adverse_collapse_ratio: f64,
    /// Faz 35.1: Kademede gerçek işlemlerle eritilen kümülatif hacim (USD)
    pub filled_by_trades_usd: f64,
    /// Faz 35.1: İşlem olmadan pasif emir iptaliyle (Pull) buharlaşan hacim (USD)
    pub cancelled_ahead_usd: f64,
    /// Faz 35.1: Hayalet likidite iptal oranı eşiği (varsayılan %70 = 0.70)
    pub phantom_cancel_ratio_threshold: f64,
    /// Faz 35.2: Mikro-envanter acil boşaltma makas tamponu (bps, varsayılan 3.0 bps)
    pub panic_bleed_spread_bps: f64,
}

/// Faz 35.1: Kuyruk Buharlaşma & İptal Oranı Analizcisi tip takma adı
pub type QueueDepletionTracker = QueuePositionTracker;

impl QueuePositionTracker {
    pub fn new(direction: Side, entry_price: f64, queue_ahead_usd: f64, now_ms: u64) -> Self {
        let initial_queue = queue_ahead_usd.max(0.0);
        let (status, remaining, fill_ms) = if initial_queue <= 0.0 {
            (QueueOrderStatus::Filled, 0.0, Some(now_ms))
        } else {
            (QueueOrderStatus::PendingInQueue, initial_queue, None)
        };

        Self {
            direction,
            entry_price: entry_price.max(1e-8),
            initial_queue_ahead_usd: initial_queue,
            remaining_queue_ahead_usd: remaining,
            status,
            placed_at_ms: now_ms,
            fill_timestamp_ms: fill_ms,
            initial_support_depth_usd: 0.0,
            bounce_threshold_bps: 8.0,
            adverse_window_ms: 500,
            adverse_collapse_ratio: 0.70,
            filled_by_trades_usd: 0.0,
            cancelled_ahead_usd: 0.0,
            phantom_cancel_ratio_threshold: 0.70,
            panic_bleed_spread_bps: 3.0,
        }
    }

    /// Önümüzdeki kuyruğun erime yüzdesi (%0.0 - %100.0).
    pub fn queue_depletion_pct(&self) -> f64 {
        if self.initial_queue_ahead_usd <= 0.0 {
            100.0
        } else {
            ((self.initial_queue_ahead_usd - self.remaining_queue_ahead_usd)
                / self.initial_queue_ahead_usd
                * 100.0)
                .clamp(0.0, 100.0)
        }
    }

    /// Faz 35.1: Seviyede eriyen toplam hacim içindeki pasif iptal oranını döndürür (0.0 - 1.0).
    pub fn cancel_ratio(&self) -> f64 {
        let total_depleted = self.filled_by_trades_usd + self.cancelled_ahead_usd;
        if total_depleted <= 0.0 {
            0.0
        } else {
            (self.cancelled_ahead_usd / total_depleted).clamp(0.0, 1.0)
        }
    }

    /// Faz 35.1: Kademede bekleyen güncel derinlik (`current_level_depth_usd`) ile
    /// pasif emir çekilmelerini (cancellations/spoof pull) hesaplar.
    /// Eğer seviyedeki hacim %70+ oranında iptal ile eridiyse `PhantomCancellationVeto` döner.
    pub fn on_depth_update(
        &mut self,
        current_level_depth_usd: f64,
        _now_ms: u64,
    ) -> QueueOrderStatus {
        if self.status != QueueOrderStatus::PendingInQueue {
            return self.status;
        }

        let baseline_depth = self.initial_support_depth_usd.max(self.initial_queue_ahead_usd);
        if baseline_depth > 0.0 && current_level_depth_usd < baseline_depth {
            let total_level_depletion = baseline_depth - current_level_depth_usd;
            let cancelled = (total_level_depletion - self.filled_by_trades_usd).max(0.0);
            self.cancelled_ahead_usd = cancelled;

            // Seviyedeki toplam hacim başlangıç derinliğinin en az %20'si kadar erimişse
            // ve bu erimenin %70+'ı trade olmadan iptalle buharlaşmışsa
            let total_eroded = self.filled_by_trades_usd + self.cancelled_ahead_usd;
            if total_eroded >= baseline_depth * 0.20 {
                let ratio = self.cancel_ratio();
                if ratio >= self.phantom_cancel_ratio_threshold {
                    self.status = QueueOrderStatus::PhantomCancellationVeto;
                    return self.status;
                }
            }
        }

        self.status
    }

    /// Gerçekleşen piyasa işlemiyle (`trade_price`, `trade_notional_usd`) kuyruk erimesini veya sekme/kaçan fırsatı günceller.
    pub fn on_trade(
        &mut self,
        trade_price: f64,
        trade_notional_usd: f64,
        now_ms: u64,
    ) -> QueueOrderStatus {
        if self.status != QueueOrderStatus::PendingInQueue {
            return self.status;
        }

        let bounce_ratio = self.bounce_threshold_bps / 10_000.0;
        let bounced = match self.direction {
            Side::Bid => trade_price >= self.entry_price * (1.0 + bounce_ratio),
            Side::Ask => trade_price <= self.entry_price * (1.0 - bounce_ratio),
        };

        if bounced {
            self.status = QueueOrderStatus::UnfilledMissedMove;
            return self.status;
        }

        let is_at_or_crossing_entry = match self.direction {
            Side::Bid => trade_price <= self.entry_price,
            Side::Ask => trade_price >= self.entry_price,
        };

        if is_at_or_crossing_entry && trade_notional_usd > 0.0 {
            self.filled_by_trades_usd += trade_notional_usd;
            self.remaining_queue_ahead_usd =
                (self.remaining_queue_ahead_usd - trade_notional_usd).max(0.0);
            if self.remaining_queue_ahead_usd <= 0.0 {
                self.status = QueueOrderStatus::Filled;
                self.fill_timestamp_ms = Some(now_ms);
            }
        }

        self.status
    }

    /// Dolum gerçekleştikten sonraki ilk `adverse_window_ms` (varsayılan 500 ms) içinde tahtada
    /// destek derinliğinin `%70` veya daha fazla çöküp çökmediğini kontrol eder.
    pub fn check_adverse_selection(
        &mut self,
        current_support_depth_usd: f64,
        now_ms: u64,
    ) -> bool {
        if self.status != QueueOrderStatus::Filled {
            return false;
        }
        let Some(fill_ms) = self.fill_timestamp_ms else {
            return false;
        };

        if now_ms <= fill_ms.saturating_add(self.adverse_window_ms) {
            if self.initial_support_depth_usd > 0.0
                && current_support_depth_usd
                    <= self.initial_support_depth_usd * (1.0 - self.adverse_collapse_ratio)
            {
                self.status = QueueOrderStatus::PanicBleedIoc;
                return true;
            }
        }

        false
    }

    /// UI ve panellerde gösterilecek durum rozeti.
    pub fn badge_str(&self) -> String {
        match self.status {
            QueueOrderStatus::PendingInQueue => format!(
                "⏳ SIRA: %{:.1} eridi (${:.0} / ${:.0} kaldı) [İptal: %{:.0}]",
                self.queue_depletion_pct(),
                self.remaining_queue_ahead_usd,
                self.initial_queue_ahead_usd,
                self.cancel_ratio() * 100.0
            ),
            QueueOrderStatus::Filled => "⚡ DOLDU (Kuyruk Tükendi)".to_string(),
            QueueOrderStatus::UnfilledMissedMove => format!(
                "🚫 DOLMADI / KAÇAN FIRSAT (Fiyat >= {:.1} bps sekti)",
                self.bounce_threshold_bps
            ),
            QueueOrderStatus::EvacuatedAdverseSelection => format!(
                "🛡️ ALK TAHLİYESİ ({}ms içinde tahta %{:.0} çöktü)",
                self.adverse_window_ms,
                self.adverse_collapse_ratio * 100.0
            ),
            QueueOrderStatus::PhantomCancellationVeto => format!(
                "👻 HAYALET DERİNLİK VETOSU (İptal Oranı %{:.0} >= %{:.0})",
                self.cancel_ratio() * 100.0,
                self.phantom_cancel_ratio_threshold * 100.0
            ),
            QueueOrderStatus::PanicBleedIoc => format!(
                "🚨 MİKRO-ENVANTER ACİL BOŞALTMA ({}ms içinde tahta %{:.0} çöktü)",
                self.adverse_window_ms,
                self.adverse_collapse_ratio * 100.0
            ),
        }
    }
}

/// Faz 25: `logs/compounding_journal.csv` dosyasına yazılan ve 60 günlük `2x` (`$100 -> $200`) eğrisini besleyen işlem kaydı.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompoundingJournalEntry {
    pub timestamp: String,
    pub day: u32,
    pub exchange: String,
    pub symbol: String,
    pub direction: Side,
    pub entry_price: f64,
    pub initial_stop: f64,
    pub tp1_price: f64,
    pub tp2_price: f64,
    pub close_reason: TicketCloseReason,
    pub position_size_usd: f64,
    pub tp1_locked_net_usd: f64,
    pub tp2_net_usd: f64,
    pub total_net_pnl_usd: f64,
    pub equity_before_usd: f64,
    pub equity_after_usd: f64,
    pub growth_pct: f64,
    pub progress_2x_pct: f64,
}

impl CompoundingJournalEntry {
    pub fn to_csv_row(&self) -> String {
        format!(
            "{},{},{},{},{},{:.6},{:.6},{:.6},{:.6},{},{:.2},{:.4},{:.4},{:.4},{:.2},{:.2},{:.2},{:.1}\n",
            self.timestamp,
            self.day,
            self.exchange,
            self.symbol,
            self.direction.as_str(),
            self.entry_price,
            self.initial_stop,
            self.tp1_price,
            self.tp2_price,
            self.close_reason.as_str(),
            self.position_size_usd,
            self.tp1_locked_net_usd,
            self.tp2_net_usd,
            self.total_net_pnl_usd,
            self.equity_before_usd,
            self.equity_after_usd,
            self.growth_pct,
            self.progress_2x_pct,
        )
    }
}

/// Faz 33.1: Çok Kademeli Defter Kayma Hesaplayıcısı (`RealizedSlippageEngine`).
/// Stop ve TP tetiklendiğinde tek sabit fiyat yerine, defterdeki ilk 3 derinlik kademesinin
/// ağırlıklı ortalama fiyatını (`VWAP Execution`) baz alarak reel PnL ve kayma hesaplar.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RealizedSlippageEngine {
    /// VWAP hesaplanacak maksimum kademe derinliği (varsayılan: 3)
    pub max_depth_levels: usize,
    /// 3 kademe yetersiz kaldığında kalan açık hacim için sığ tahta ek kayma cezası (bps, varsayılan: 5.0 bps)
    pub thin_book_penalty_bps: f64,
}

impl Default for RealizedSlippageEngine {
    fn default() -> Self {
        Self {
            max_depth_levels: 3,
            thin_book_penalty_bps: 5.0,
        }
    }
}

/// Faz 33.1: Gerçekleşen VWAP çıkış sonucu.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RealizedExecutionResult {
    /// Gerçekleşen ağırlıklı ortalama çıkış fiyatı (VWAP)
    pub vwap_price: f64,
    /// Nominal tetik fiyatına göre gerçekleşen kayma (baz puan, bps)
    pub slippage_bps: f64,
    /// Tahta derinliğinin yeterli olup olmadığı (ilk 3 kademede dolduysa true)
    pub fully_absorbed_by_top_levels: bool,
}

impl RealizedSlippageEngine {
    pub fn new(max_depth_levels: usize, thin_book_penalty_bps: f64) -> Self {
        Self {
            max_depth_levels: max_depth_levels.max(1),
            thin_book_penalty_bps: thin_book_penalty_bps.max(0.0),
        }
    }

    /// Pozisyon kapatılırken (Long için Bid tahtası, Short için Ask tahtası)
    /// ilk 3 kademe üzerinden VWAP çıkış fiyatını hesaplar.
    pub fn calculate_vwap_execution(
        &self,
        position_direction: Side,
        trigger_price: f64,
        required_notional_usd: f64,
        levels: &[PriceLevel],
    ) -> RealizedExecutionResult {
        if !trigger_price.is_finite() || trigger_price <= 0.0 || required_notional_usd <= 0.0 {
            return RealizedExecutionResult {
                vwap_price: trigger_price,
                slippage_bps: 0.0,
                fully_absorbed_by_top_levels: true,
            };
        }

        if levels.is_empty() {
            return RealizedExecutionResult {
                vwap_price: trigger_price,
                slippage_bps: 0.0,
                fully_absorbed_by_top_levels: true,
            };
        }

        let mut remaining_needed = required_notional_usd;
        let mut weighted_sum = 0.0;
        let mut total_filled = 0.0;
        let mut last_level_price = trigger_price;

        for level in levels.iter().take(self.max_depth_levels) {
            if level.price <= 0.0 || level.notional_usd <= 0.0 {
                continue;
            }
            last_level_price = level.price;
            let fill_slice = remaining_needed.min(level.notional_usd);
            if fill_slice > 0.0 {
                weighted_sum += level.price * fill_slice;
                total_filled += fill_slice;
                remaining_needed -= fill_slice;
                if remaining_needed <= 1e-6 {
                    break;
                }
            }
        }

        let fully_absorbed = remaining_needed <= 1e-6;

        if remaining_needed > 1e-6 {
            // Sığ tahta: İlk 3 kademedeki likidite pozisyonu karşılamaya yetmedi!
            // Kalan kısım tahtanın daha da derinine kayarak ceza yer.
            let penalty_ratio = self.thin_book_penalty_bps / 10_000.0;
            let penalized_price = match position_direction {
                Side::Bid => last_level_price * (1.0 - penalty_ratio),
                Side::Ask => last_level_price * (1.0 + penalty_ratio),
            };
            weighted_sum += penalized_price * remaining_needed;
            total_filled += remaining_needed;
        }

        let vwap_price = if total_filled > 1e-6 {
            weighted_sum / total_filled
        } else {
            trigger_price
        };

        let slippage_bps = match position_direction {
            Side::Bid => ((trigger_price - vwap_price) / trigger_price) * 10_000.0,
            Side::Ask => ((vwap_price - trigger_price) / trigger_price) * 10_000.0,
        };

        RealizedExecutionResult {
            vwap_price,
            slippage_bps: slippage_bps.max(0.0),
            fully_absorbed_by_top_levels: fully_absorbed,
        }
    }
}

/// Faz 25: Kuyruk Korumalı ve Parçalı Kâr Kilitleyen (`Scale-Out %50 TP1 + Risk-Free Breakeven`) İşlem Bileti (`[g]`).
///
/// İğne değmesini dolum sanan kağıt üstü yanılsamaları önlemek için `TP1` ve `TP2` seviyelerinin
/// `fill_buffer_bps` (varsayılan `2.5 bps`) komisyon/kayma payıyla geçilmesini şart koşar.
#[derive(Debug, Clone, PartialEq)]
pub struct GuidedSniperTicket {
    pub exchange: String,
    pub symbol: String,
    pub direction: Side,
    pub entry_price: f64,
    pub initial_stop_loss: f64,
    /// Aktif Stop-Loss: 1. kademede `initial_stop_loss`, `TP1` alındıktan sonra `breakeven_stop_price`!
    pub active_stop_loss: f64,
    /// `Giriş + Komisyon` tam başabaş (Risk-Free Breakeven) stop fiyatı
    pub breakeven_stop_price: f64,
    pub tp1_price: f64,
    pub tp2_price: f64,
    pub position_size_usd: f64,
    /// Kalan açık pozisyon oranı (`1.0` -> `0.5` -> `0.0`)
    pub remaining_fraction: f64,
    /// Çift yönlü komisyon + kayma oranı (`bps`, varsayılan `7.0 bps`)
    pub roundtrip_fee_bps: f64,
    /// Limit emrin gerçekten dolduğunu doğrulayan iğne koruması (`bps`, varsayılan `2.5 bps`)
    pub fill_buffer_bps: f64,
    pub stage: SniperTicketStage,
    /// Faz 31: L2 Kuyruk ve Aleyhte Seçilim Takipçisi
    pub queue_tracker: Option<QueuePositionTracker>,
    /// Faz 33.1: Çok Kademeli Defter Kayma Motoru (`RealizedSlippageEngine`)
    pub slippage_engine: RealizedSlippageEngine,
    /// Faz 37.1: Stop çıkışlarında 10 kademelik stop/tasfiye şelalesi modeli
    pub cascade_model: CascadeSlippageMultiplier,
    /// Faz 37.1: Son stop çıkışında emrimizden önce tahtayı yiyen tahmini şelale hacmi (USD)
    pub last_cascade_ahead_usd: f64,
    /// Stop ve TP kapanışlarında gerçekleşen son ağırlıklı kayma (bps)
    pub last_realized_slippage_bps: f64,
    /// 1. Kademede (`TP1`) realize edilip cebimize kilitlenen `%50` net kâr (`USD`)
    pub tp1_realized_net_usd: f64,
    /// 2. Kademede (`TP2` veya Breakeven/Stop) kalan `%50`'den realize edilen net PnL (`USD`)
    pub tp2_realized_net_usd: f64,
    pub last_mark_price: f64,
    pub opened_at_ms: u64,
    pub close_reason: Option<TicketCloseReason>,
}

impl GuidedSniperTicket {
    /// Yeni bir Parçalı Kâr Kilitleyen (`%50 TP1 + Breakeven`) işlem bileti oluşturur.
    pub fn new(
        exchange: impl Into<String>,
        symbol: impl Into<String>,
        direction: Side,
        entry_price: f64,
        initial_stop_loss: f64,
        tp1_price: f64,
        tp2_price: f64,
        position_size_usd: f64,
        roundtrip_fee_bps: f64,
        now_ms: u64,
    ) -> Self {
        let safe_entry = entry_price.max(1e-8);
        let fee_ratio = (roundtrip_fee_bps.max(2.0)) / 10_000.0;
        // Tam Risk-Free Breakeven = Giriş + Komisyon
        let breakeven_stop_price = match direction {
            Side::Bid => safe_entry * (1.0 + fee_ratio),
            Side::Ask => safe_entry * (1.0 - fee_ratio),
        };

        Self {
            exchange: exchange.into(),
            symbol: symbol.into(),
            direction,
            entry_price: safe_entry,
            initial_stop_loss,
            active_stop_loss: initial_stop_loss,
            breakeven_stop_price,
            tp1_price,
            tp2_price,
            position_size_usd: position_size_usd.max(10.0),
            remaining_fraction: 1.0,
            roundtrip_fee_bps: roundtrip_fee_bps.max(2.0),
            fill_buffer_bps: 2.5,
            stage: SniperTicketStage::Stage1FullPosition,
            queue_tracker: None,
            slippage_engine: RealizedSlippageEngine::default(),
            cascade_model: CascadeSlippageMultiplier::default(),
            last_cascade_ahead_usd: 0.0,
            last_realized_slippage_bps: 0.0,
            tp1_realized_net_usd: 0.0,
            tp2_realized_net_usd: 0.0,
            last_mark_price: safe_entry,
            opened_at_ms: now_ms,
            close_reason: None,
        }
    }

    /// Faz 31: L2 Limit emir için önünde bekleyen kuyruk hacmini (`queue_ahead_usd`) ve destek derinliğini tanımlar.
    pub fn with_queue_ahead(
        mut self,
        queue_ahead_usd: f64,
        initial_support_depth_usd: f64,
        now_ms: u64,
    ) -> Self {
        let mut tracker =
            QueuePositionTracker::new(self.direction, self.entry_price, queue_ahead_usd, now_ms);
        tracker.initial_support_depth_usd = initial_support_depth_usd;
        if tracker.status == QueueOrderStatus::Filled {
            self.stage = SniperTicketStage::Stage1FullPosition;
        } else {
            self.stage = SniperTicketStage::PendingLimitQueue;
        }
        self.queue_tracker = Some(tracker);
        self
    }

    /// Faz 21 `SniperTradePlan` üzerinden doğrudan işlem bileti başlatır.
    pub fn from_sniper_plan(
        exchange: impl Into<String>,
        symbol: impl Into<String>,
        plan: &SniperTradePlan,
        position_size_usd: f64,
        roundtrip_fee_bps: f64,
        now_ms: u64,
    ) -> Self {
        Self::new(
            exchange,
            symbol,
            plan.direction,
            plan.entry_price,
            plan.stop_loss_price,
            plan.tp1_price,
            plan.tp2_price,
            position_size_usd,
            roundtrip_fee_bps,
            now_ms,
        )
    }

    /// `TP1` limit emrinin sadece iğne değmesiyle değil, komisyon/kayma tamponuyla (`fill_buffer_bps`)
    /// gerçekten dolduğunu doğrulayan tetik fiyatı.
    pub fn tp1_fill_trigger_price(&self) -> f64 {
        let buf = self.fill_buffer_bps / 10_000.0;
        match self.direction {
            Side::Bid => self.tp1_price * (1.0 + buf),
            Side::Ask => self.tp1_price * (1.0 - buf),
        }
    }

    /// `TP2` limit emrinin komisyon/kayma tamponuyla (`fill_buffer_bps`) dolum tetik fiyatı.
    pub fn tp2_fill_trigger_price(&self) -> f64 {
        let buf = self.fill_buffer_bps / 10_000.0;
        match self.direction {
            Side::Bid => self.tp2_price * (1.0 + buf),
            Side::Ask => self.tp2_price * (1.0 - buf),
        }
    }

    /// Belirtilen çıkış fiyatı ve pozisyon dilimi (`notional_usd`) için komisyon düşülmüş net PnL (`USD`) hesaplar.
    fn calc_slice_net_pnl_usd(&self, exit_price: f64, slice_notional_usd: f64) -> f64 {
        let raw_move_ratio = match self.direction {
            Side::Bid => (exit_price - self.entry_price) / self.entry_price,
            Side::Ask => (self.entry_price - exit_price) / self.entry_price,
        };
        let fee_ratio = self.roundtrip_fee_bps / 10_000.0;
        slice_notional_usd * (raw_move_ratio - fee_ratio)
    }

    /// Açık kalan pozisyonun anlık (`last_mark_price`) gerçekleşmemiş net PnL değerini (`USD`) döndürür.
    pub fn unrealized_net_pnl_usd(&self) -> f64 {
        if self.stage == SniperTicketStage::Closed || self.remaining_fraction <= 0.0 {
            return 0.0;
        }
        let open_notional = self.position_size_usd * self.remaining_fraction;
        self.calc_slice_net_pnl_usd(self.last_mark_price, open_notional)
    }

    /// Kilitlenmiş `TP1` kârı + açık/kapanmış `TP2` net PnL toplamını (`USD`) döndürür.
    pub fn total_net_pnl_usd(&self) -> f64 {
        if self.stage == SniperTicketStage::Closed {
            self.tp1_realized_net_usd + self.tp2_realized_net_usd
        } else {
            self.tp1_realized_net_usd + self.unrealized_net_pnl_usd()
        }
    }

    /// Faz 35.1: Canlı kademe derinliği güncellemesiyle kuyruk buharlaşmasını ve hayalet likidite iptallerini denetler.
    pub fn on_depth_tick(
        &mut self,
        current_level_depth_usd: f64,
        now_ms: u64,
    ) -> Option<TicketCloseReason> {
        if self.stage == SniperTicketStage::PendingLimitQueue {
            if let Some(tracker) = self.queue_tracker.as_mut() {
                let status = tracker.on_depth_update(current_level_depth_usd, now_ms);
                if status == QueueOrderStatus::PhantomCancellationVeto {
                    self.tp1_realized_net_usd = 0.0;
                    self.tp2_realized_net_usd = 0.0;
                    self.remaining_fraction = 0.0;
                    self.stage = SniperTicketStage::Closed;
                    self.close_reason = Some(TicketCloseReason::PhantomLiquiditySpoofPull);
                    return self.close_reason;
                }
            }
        }
        None
    }

    /// Faz 31: Canlı işlem akışı (`trade_price`, `trade_notional_usd`, `current_support_depth_usd`, `now_ms`) ile bilet durumunu günceller.
    pub fn on_trade_tick(
        &mut self,
        trade_price: f64,
        trade_notional_usd: f64,
        current_support_depth_usd: f64,
        now_ms: u64,
    ) -> Option<TicketCloseReason> {
        self.on_trade_tick_with_depth(
            trade_price,
            trade_notional_usd,
            current_support_depth_usd,
            now_ms,
            &[],
        )
    }

    /// Faz 33.1 & Faz 35: Canlı işlem akışı ve emir defteri derinlik kademeleri (`exit_levels`) ile bilet durumunu günceller:
    /// - Stop veya TP tetiklendiğinde tek sabit fiyat yerine ilk 3 derinlik kademesinin ağırlıklı ortalama fiyatını (`VWAP Execution`) baz alır.
    /// - `PendingLimitQueue`: Kademede bekleyen hacmin %70+'ı trade olmadan iptal edildiyse (`PhantomCancellationVeto`) spoof tuzağı vetosuyla iptal edilir.
    /// - `Stage1FullPosition`: Dolum sonrası ilk 500 ms içinde destek %70+ çökerse (`Micro-Inventory Panic Bleed`) acil IOC ile çıkış yapılır.
    pub fn on_trade_tick_with_depth(
        &mut self,
        trade_price: f64,
        trade_notional_usd: f64,
        current_support_depth_usd: f64,
        now_ms: u64,
        exit_levels: &[PriceLevel],
    ) -> Option<TicketCloseReason> {
        if !trade_price.is_finite() || trade_price <= 0.0 || self.stage == SniperTicketStage::Closed {
            return None;
        }
        self.last_mark_price = trade_price;

        if self.stage == SniperTicketStage::PendingLimitQueue {
            if let Some(tracker) = self.queue_tracker.as_mut() {
                // Faz 35.1: Destek derinliği bilgisi geldiyse önce hayalet likidite iptallerini denetle
                if current_support_depth_usd > 0.0 {
                    let depth_status = tracker.on_depth_update(current_support_depth_usd, now_ms);
                    if depth_status == QueueOrderStatus::PhantomCancellationVeto {
                        self.tp1_realized_net_usd = 0.0;
                        self.tp2_realized_net_usd = 0.0;
                        self.remaining_fraction = 0.0;
                        self.stage = SniperTicketStage::Closed;
                        self.close_reason = Some(TicketCloseReason::PhantomLiquiditySpoofPull);
                        return self.close_reason;
                    }
                }

                let status = tracker.on_trade(trade_price, trade_notional_usd, now_ms);
                match status {
                    QueueOrderStatus::UnfilledMissedMove => {
                        self.tp1_realized_net_usd = 0.0;
                        self.tp2_realized_net_usd = 0.0;
                        self.remaining_fraction = 0.0;
                        self.stage = SniperTicketStage::Closed;
                        self.close_reason = Some(TicketCloseReason::UnfilledMissedMove);
                        return self.close_reason;
                    }
                    QueueOrderStatus::PhantomCancellationVeto => {
                        self.tp1_realized_net_usd = 0.0;
                        self.tp2_realized_net_usd = 0.0;
                        self.remaining_fraction = 0.0;
                        self.stage = SniperTicketStage::Closed;
                        self.close_reason = Some(TicketCloseReason::PhantomLiquiditySpoofPull);
                        return self.close_reason;
                    }
                    QueueOrderStatus::Filled => {
                        if tracker.initial_support_depth_usd <= 0.0 {
                            tracker.initial_support_depth_usd = current_support_depth_usd;
                        }
                        self.stage = SniperTicketStage::Stage1FullPosition;
                    }
                    QueueOrderStatus::PendingInQueue => {
                        return None;
                    }
                    QueueOrderStatus::EvacuatedAdverseSelection | QueueOrderStatus::PanicBleedIoc => {
                        // Pending durumundan doğrudan buraya geçilmez
                    }
                }
            } else {
                self.stage = SniperTicketStage::Stage1FullPosition;
            }
        }

        if self.stage == SniperTicketStage::Stage1FullPosition {
            // Faz 31.2 & Faz 35.2: Aleyhte Seçilim Kalkanı ve Mikro-Envanter Acil Boşaltma (Micro-Inventory Panic Bleed)
            // Dolum sonrası ilk 500 ms içinde destek derinliği %70+ çökerse
            if let Some(tracker) = self.queue_tracker.as_mut() {
                if tracker.check_adverse_selection(current_support_depth_usd, now_ms) {
                    if exit_levels.is_empty() {
                        let fee_ratio = self.roundtrip_fee_bps / 10_000.0;
                        self.tp1_realized_net_usd = 0.0;
                        self.tp2_realized_net_usd = -self.position_size_usd * fee_ratio;
                        self.remaining_fraction = 0.0;
                        self.stage = SniperTicketStage::Closed;
                        self.close_reason = Some(TicketCloseReason::AdverseSelectionEvacuation);
                        return self.close_reason;
                    } else {
                        let execution = self.slippage_engine.calculate_vwap_execution(
                            self.direction,
                            self.entry_price,
                            self.position_size_usd,
                            exit_levels,
                        );
                        self.last_realized_slippage_bps = execution.slippage_bps;
                        self.tp1_realized_net_usd = 0.0;
                        self.tp2_realized_net_usd = self.calc_slice_net_pnl_usd(
                            execution.vwap_price,
                            self.position_size_usd,
                        );
                        self.remaining_fraction = 0.0;
                        self.stage = SniperTicketStage::Closed;
                        self.close_reason = Some(TicketCloseReason::MicroInventoryPanicBleed);
                        return self.close_reason;
                    }
                }
            }
        }

        self.evaluate_price_levels(trade_price, exit_levels)
    }

    /// Canlı işlem fiyatını (`mark_price`) değerlendirir:
    /// - 1. Kademede `TP1` kuyruk korumalı tetik geçildiyse pozisyonun `%50`'sini net kârla kapatır
    ///   ve kalan `%50`'nin stopunu `Giriş + Komisyon (Tam Risk-Free Breakeven)` seviyesine çeker.
    /// - 2. Kademede fiyat geri dönerse kalan `%50` Breakeven stopta `$0.00` zararla kapanır (`TP1` kârı %100 korunur),
    ///   `TP2` geçilirse kalan `%50` de `TP2` kârıyla kapatılır.
    /// - Pozisyon tamamen kapandıysa `Some(TicketCloseReason)` döndürür.
    pub fn on_price_tick(&mut self, mark_price: f64) -> Option<TicketCloseReason> {
        self.on_trade_tick(mark_price, 0.0, 0.0, 0)
    }

    /// Kademeli SL ve TP tetik kontrollerini çalıştırır (Faz 33.1: VWAP defter derinliği ile).
    fn evaluate_price_levels(
        &mut self,
        mark_price: f64,
        exit_levels: &[PriceLevel],
    ) -> Option<TicketCloseReason> {
        if self.stage == SniperTicketStage::Stage1FullPosition {
            // 1. Önce İlk Stop-Loss kontrolü
            let hit_initial_sl = match self.direction {
                Side::Bid => mark_price <= self.active_stop_loss,
                Side::Ask => mark_price >= self.active_stop_loss,
            };
            if hit_initial_sl {
                // Faz 37.1: Stop piyasa emridir; diğer stoplarla birlikte 10 kademelik şelaleye girer
                let (exit_price, slippage_bps) = if exit_levels.is_empty() {
                    (self.active_stop_loss, 0.0)
                } else {
                    let execution = self.cascade_model.simulate_stop_exit(
                        self.direction,
                        self.active_stop_loss,
                        self.position_size_usd,
                        exit_levels,
                    );
                    self.last_cascade_ahead_usd = execution.cascade_ahead_usd;
                    (execution.vwap_price, execution.slippage_bps)
                };
                self.last_realized_slippage_bps = slippage_bps;
                let net_loss =
                    self.calc_slice_net_pnl_usd(exit_price, self.position_size_usd);
                self.tp1_realized_net_usd = 0.0;
                self.tp2_realized_net_usd = net_loss;
                self.remaining_fraction = 0.0;
                self.stage = SniperTicketStage::Closed;
                self.close_reason = Some(TicketCloseReason::InitialStopLossHit);
                return self.close_reason;
            }

            // 2. TP1 Kuyruk Korumalı (%50 Scale-Out) Dolum Kontrolü
            let tp1_trigger = self.tp1_fill_trigger_price();
            let hit_tp1 = match self.direction {
                Side::Bid => mark_price >= tp1_trigger,
                Side::Ask => mark_price <= tp1_trigger,
            };
            if hit_tp1 {
                let half_notional = self.position_size_usd * 0.5;
                let (exit_price, slippage_bps) = if exit_levels.is_empty() {
                    (self.tp1_price, 0.0)
                } else {
                    let execution = self.slippage_engine.calculate_vwap_execution(
                        self.direction,
                        self.tp1_price,
                        half_notional,
                        exit_levels,
                    );
                    (execution.vwap_price, execution.slippage_bps)
                };
                self.last_realized_slippage_bps = slippage_bps;
                self.tp1_realized_net_usd = self.calc_slice_net_pnl_usd(exit_price, half_notional);
                self.remaining_fraction = 0.5;
                self.active_stop_loss = self.breakeven_stop_price;
                self.stage = SniperTicketStage::Stage2ScaleOutBreakeven;

                // Aynı fiyat adımı TP2 tetiğini de geçtiyse kalan %50'yi de TP2'den kapat
                let tp2_trigger = self.tp2_fill_trigger_price();
                let hit_tp2 = match self.direction {
                    Side::Bid => mark_price >= tp2_trigger,
                    Side::Ask => mark_price <= tp2_trigger,
                };
                if hit_tp2 {
                    let (exit_price2, slippage_bps2) = if exit_levels.is_empty() {
                        (self.tp2_price, 0.0)
                    } else {
                        let execution2 = self.slippage_engine.calculate_vwap_execution(
                            self.direction,
                            self.tp2_price,
                            half_notional,
                            exit_levels,
                        );
                        (execution2.vwap_price, execution2.slippage_bps)
                    };
                    self.last_realized_slippage_bps = slippage_bps2;
                    self.tp2_realized_net_usd =
                        self.calc_slice_net_pnl_usd(exit_price2, half_notional);
                    self.remaining_fraction = 0.0;
                    self.stage = SniperTicketStage::Closed;
                    self.close_reason = Some(TicketCloseReason::Tp2FullTargetHit);
                    return self.close_reason;
                }
                return None;
            }
        } else if self.stage == SniperTicketStage::Stage2ScaleOutBreakeven {
            let half_notional = self.position_size_usd * 0.5;

            // 1. Kalan %50 için Tam Risk-Free Breakeven (Giriş + Komisyon) Stop kontrolü
            let hit_breakeven_sl = match self.direction {
                Side::Bid => mark_price <= self.active_stop_loss,
                Side::Ask => mark_price >= self.active_stop_loss,
            };
            if hit_breakeven_sl {
                if exit_levels.is_empty() {
                    self.last_realized_slippage_bps = 0.0;
                    self.tp2_realized_net_usd = 0.0;
                } else {
                    // Faz 37.1: Başabaş stopu da piyasa emridir; şelale modeliyle doldurulur
                    let execution = self.cascade_model.simulate_stop_exit(
                        self.direction,
                        self.active_stop_loss,
                        half_notional,
                        exit_levels,
                    );
                    self.last_cascade_ahead_usd = execution.cascade_ahead_usd;
                    self.last_realized_slippage_bps = execution.slippage_bps;
                    self.tp2_realized_net_usd =
                        self.calc_slice_net_pnl_usd(execution.vwap_price, half_notional);
                }
                self.remaining_fraction = 0.0;
                self.stage = SniperTicketStage::Closed;
                self.close_reason = Some(TicketCloseReason::Tp1LockedThenBreakevenStop);
                return self.close_reason;
            }

            // 2. Kalan %50 için TP2 Kuyruk Korumalı Dolum Kontrolü
            let tp2_trigger = self.tp2_fill_trigger_price();
            let hit_tp2 = match self.direction {
                Side::Bid => mark_price >= tp2_trigger,
                Side::Ask => mark_price <= tp2_trigger,
            };
            if hit_tp2 {
                let (exit_price, slippage_bps) = if exit_levels.is_empty() {
                    (self.tp2_price, 0.0)
                } else {
                    let execution = self.slippage_engine.calculate_vwap_execution(
                        self.direction,
                        self.tp2_price,
                        half_notional,
                        exit_levels,
                    );
                    (execution.vwap_price, execution.slippage_bps)
                };
                self.last_realized_slippage_bps = slippage_bps;
                self.tp2_realized_net_usd =
                    self.calc_slice_net_pnl_usd(exit_price, half_notional);
                self.remaining_fraction = 0.0;
                self.stage = SniperTicketStage::Closed;
                self.close_reason = Some(TicketCloseReason::Tp2FullTargetHit);
                return self.close_reason;
            }
        }

        None
    }

    /// Açık pozisyonu anlık fiyattan (`last_mark_price`) manuel kapatır.
    pub fn close_manually(&mut self) -> Option<TicketCloseReason> {
        if self.stage == SniperTicketStage::Closed {
            return None;
        }
        let open_notional = self.position_size_usd * self.remaining_fraction;
        self.tp2_realized_net_usd = self.calc_slice_net_pnl_usd(self.last_mark_price, open_notional);
        self.remaining_fraction = 0.0;
        self.stage = SniperTicketStage::Closed;
        self.close_reason = Some(TicketCloseReason::ManualClose);
        self.close_reason
    }
}

/// Faz 25: Başlangıç sermayesinden `2x` (`+100%`) hedefine olan bileşik (logaritmik) tamamlanma yüzdesini hesaplar.
///
/// Örn: `$100.00 -> $128.40 (+%28.4)` için $\ln(1.284) / \ln(2.0) \approx \%36.0$ döndürür.
pub fn calculate_2x_compound_progress_pct(initial_equity: f64, current_equity: f64) -> f64 {
    if !initial_equity.is_finite()
        || !current_equity.is_finite()
        || initial_equity <= 0.0
        || current_equity <= initial_equity
    {
        return 0.0;
    }
    let ratio = current_equity / initial_equity;
    ((ratio.ln() / std::f64::consts::LN_2) * 100.0).clamp(0.0, 100.0)
}

/// Faz 25: Üst barda ve `[k]`/`[g]` ekranlarında gösterilen 60 günlük `2x` bileşik büyüme rozetini üretir:
/// `💰 Kasa: $100.00 ──► $128.40 (+%28.4) │ 2x Hedef: %36 Tamamlandı (Gün 18/60)`
pub fn format_compounding_curve_banner(vault: &KellyCompoundingVault, active_day: u32) -> String {
    let growth_pct = vault.total_growth_pct();
    let progress_pct =
        calculate_2x_compound_progress_pct(vault.initial_equity_usd, vault.current_equity_usd);
    let clamped_day = active_day.clamp(1, vault.target_days_2x);
    let sign = if growth_pct >= 0.0 { "+" } else { "" };
    format!(
        "💰 Kasa: ${:.2} ──► ${:.2} ({sign}%{:.1}) │ 2x Hedef: %{:.0} Tamamlandı (Gün {}/{})",
        vault.initial_equity_usd,
        vault.current_equity_usd,
        growth_pct,
        progress_pct.round(),
        clamped_day,
        vault.target_days_2x,
    )
}

/// Canlı oturum boyunca yakalanan anomalilerin kümülatif istatistik özeti.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SessionStats {
    pub spoof_count: usize,
    pub iceberg_count: usize,
    pub obi_shift_count: usize,
    pub sweep_count: usize,
    pub total_spoof_usd: f64,
    pub total_iceberg_usd: f64,
    pub total_sweep_usd: f64,
}

impl SessionStats {
    /// Yeni yakalanan bir anomaliyi oturum istatistiklerine ekler.
    pub fn record_anomaly(&mut self, record: &AnomalyRecord) {
        match &record.kind {
            AnomalyKind::Spoof { notional_usd, .. } => {
                self.spoof_count += 1;
                if notional_usd.is_finite() && *notional_usd > 0.0 {
                    self.total_spoof_usd += *notional_usd;
                }
            }
            AnomalyKind::Iceberg {
                price,
                executed_qty,
                ..
            } => {
                self.iceberg_count += 1;
                let notional = price * executed_qty;
                if notional.is_finite() && notional > 0.0 {
                    self.total_iceberg_usd += notional;
                }
            }
            AnomalyKind::ObiShift { .. } => {
                self.obi_shift_count += 1;
            }
            AnomalyKind::MarketSweep { total_usd, .. } => {
                self.sweep_count += 1;
                if total_usd.is_finite() && *total_usd > 0.0 {
                    self.total_sweep_usd += *total_usd;
                }
            }
        }
    }

    /// Tüm istatistik sayaçlarını sıfırlar.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Sağ panelde gösterilecek tek satırlık özet metni üretir.
    pub fn summary_line(&self, recording_enabled: bool) -> String {
        let rec_tag = if recording_enabled {
            "AKTİF"
        } else {
            "KAPALI"
        };
        format!(
            "👻 Spoof: {} ({}) │ 🧊 Ice: {} │ 💥 Sweep: {} │ 💾 Kayıt: {}",
            self.spoof_count,
            format_usd_compact(self.total_spoof_usd),
            self.iceberg_count,
            self.sweep_count,
            rec_tag
        )
    }
}

/// Diske (`JSONL` ve `CSV`) yazılan ve `Replay` modunda geri okunan yapılandırılmış anomali kaydı.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PersistedAnomalyEntry {
    pub timestamp: String,
    pub exchange: String,
    pub symbol: String,
    pub anomaly_type: String,
    pub side: String,
    pub price: f64,
    pub primary_qty: f64,
    pub secondary_qty: f64,
    pub notional_usd: f64,
    pub duration_ms: u64,
    pub fill_rate_pct: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<WhaleFingerprint>,
}

impl PersistedAnomalyEntry {
    /// Çalışma zamanındaki `AnomalyRecord` nesnesini diske kaydedilebilir yapıya dönüştürür.
    pub fn from_record(exchange: &str, symbol: &str, record: &AnomalyRecord) -> Self {
        let fingerprint = record.fingerprint.clone();

        match &record.kind {
            AnomalyKind::Spoof {
                side,
                price,
                pulled_qty,
                notional_usd,
                duration_ms,
                fill_rate_pct,
            } => Self {
                timestamp: record.timestamp.clone(),
                exchange: exchange.to_string(),
                symbol: symbol.to_string(),
                anomaly_type: "SPOOF".to_string(),
                side: side.as_str().to_string(),
                price: *price,
                primary_qty: *pulled_qty,
                secondary_qty: 0.0,
                notional_usd: *notional_usd,
                duration_ms: *duration_ms,
                fill_rate_pct: *fill_rate_pct,
                fingerprint,
            },
            AnomalyKind::Iceberg {
                side,
                price,
                visible_qty,
                executed_qty,
            } => Self {
                timestamp: record.timestamp.clone(),
                exchange: exchange.to_string(),
                symbol: symbol.to_string(),
                anomaly_type: "ICEBERG".to_string(),
                side: side.as_str().to_string(),
                price: *price,
                primary_qty: *visible_qty,
                secondary_qty: *executed_qty,
                notional_usd: price * executed_qty,
                duration_ms: 0,
                fill_rate_pct: 100.0,
                fingerprint,
            },
            AnomalyKind::ObiShift {
                previous_obi,
                current_obi,
            } => Self {
                timestamp: record.timestamp.clone(),
                exchange: exchange.to_string(),
                symbol: symbol.to_string(),
                anomaly_type: "OBI_SHIFT".to_string(),
                side: if *current_obi >= 0.0 {
                    "BID".to_string()
                } else {
                    "ASK".to_string()
                },
                price: 0.0,
                primary_qty: *previous_obi,
                secondary_qty: *current_obi,
                notional_usd: 0.0,
                duration_ms: 0,
                fill_rate_pct: 0.0,
                fingerprint,
            },
            AnomalyKind::MarketSweep {
                side,
                price_start,
                price_end,
                total_qty,
                total_usd,
                duration_ms,
                level_count,
            } => Self {
                timestamp: record.timestamp.clone(),
                exchange: exchange.to_string(),
                symbol: symbol.to_string(),
                anomaly_type: "MARKET_SWEEP".to_string(),
                side: side.as_str().to_string(),
                price: *price_start,
                primary_qty: *total_qty,
                secondary_qty: *price_end,
                notional_usd: *total_usd,
                duration_ms: *duration_ms,
                fill_rate_pct: *level_count as f64,
                fingerprint,
            },
        }
    }

    /// Diskten okunan kaydı tekrar TUI'de gösterilebilecek `AnomalyRecord` yapısına dönüştürür.
    pub fn to_anomaly_record(&self) -> AnomalyRecord {
        let parsed_side = if self.side.eq_ignore_ascii_case("BID") {
            Side::Bid
        } else {
            Side::Ask
        };

        let kind = match self.anomaly_type.as_str() {
            "SPOOF" => AnomalyKind::Spoof {
                side: parsed_side,
                price: self.price,
                pulled_qty: self.primary_qty,
                notional_usd: self.notional_usd,
                duration_ms: self.duration_ms,
                fill_rate_pct: self.fill_rate_pct,
            },
            "ICEBERG" => AnomalyKind::Iceberg {
                side: parsed_side,
                price: self.price,
                visible_qty: self.primary_qty,
                executed_qty: self.secondary_qty,
            },
            "MARKET_SWEEP" => AnomalyKind::MarketSweep {
                side: parsed_side,
                price_start: self.price,
                price_end: self.secondary_qty,
                total_qty: self.primary_qty,
                total_usd: self.notional_usd,
                duration_ms: self.duration_ms,
                level_count: self.fill_rate_pct.round() as usize,
            },
            _ => AnomalyKind::ObiShift {
                previous_obi: self.primary_qty,
                current_obi: self.secondary_qty,
            },
        };

        AnomalyRecord {
            timestamp: self.timestamp.clone(),
            kind,
            fingerprint: self.fingerprint.clone(),
        }
    }

    /// Tek bir CSV satırı üretir.
    pub fn to_csv_row(&self, headline: &str) -> String {
        let safe_headline = headline
            .replace(',', ";")
            .replace(['\r', '\n'], " ")
            .replace('"', "\"\"");
        let sig_str = self.fingerprint.as_ref().map(|f| f.signature.as_str()).unwrap_or("-");
        let conf_str = self.fingerprint.as_ref().map(|f| f.confidence_pct.to_string()).unwrap_or_else(|| "-".to_string());
        format!(
            "{},{},{},{},{},{:.4},{:.4},{:.4},{:.2},{},{:.2},\"{}\",{},{}\n",
            self.timestamp,
            self.exchange,
            self.symbol,
            self.anomaly_type,
            self.side,
            self.price,
            self.primary_qty,
            self.secondary_qty,
            self.notional_usd,
            self.duration_ms,
            self.fill_rate_pct,
            safe_headline,
            sig_str,
            conf_str,
        )
    }
}

/// Gerçek zamanlı CSV / JSONL anomali kaydedicisi, Geri Sarma (Replay) ve 60 Günlük 2x İşlem Bileti Günlüğü (`[g]`) yöneticisi.
#[derive(Debug, Clone)]
pub struct AnomalyRecorder {
    pub enabled: bool,
    pub csv_path: PathBuf,
    pub jsonl_path: PathBuf,
    /// Faz 25: 60 günlük 2x bileşik kasa günlüğü (`logs/compounding_journal.csv`) dosya yolu
    pub compounding_journal_path: PathBuf,
    /// Gölge PnL sinyal sonuçları günlüğü (`logs/shadow_outcomes.csv`) dosya yolu
    pub shadow_outcomes_path: PathBuf,
    pub stats: SessionStats,
    pub persisted_count: usize,
    /// Faz 25: `[g]` ekranında takip edilen aktif Parçalı Kâr Kilitleyen (`%50 TP1 + Breakeven`) işlem bileti
    pub active_ticket: Option<GuidedSniperTicket>,
    /// Faz 25: Oturum boyunca tamamlanan işlem bileti kayıtları
    pub journal_entries: Vec<CompoundingJournalEntry>,
    /// Faz 25: 60 günlük `2x` (`$100 -> $200`) bileşik büyüme takvimindeki aktif gün (`1..=60`)
    pub active_compounding_day: u32,
}

impl Default for AnomalyRecorder {
    fn default() -> Self {
        Self::new()
    }
}

impl AnomalyRecorder {
    pub fn new() -> Self {
        Self {
            // Birim testlerinde çalışma dizinine dosya yazmamak için varsayılan olarak kapalı,
            // gerçek çalışmada (`cargo run`) varsayılan olarak açık başlar.
            enabled: !cfg!(test),
            csv_path: PathBuf::from(DEFAULT_CSV_LOG_PATH),
            jsonl_path: PathBuf::from(DEFAULT_JSONL_LOG_PATH),
            compounding_journal_path: PathBuf::from(DEFAULT_COMPOUNDING_JOURNAL_PATH),
            shadow_outcomes_path: PathBuf::from(DEFAULT_SHADOW_OUTCOMES_PATH),
            stats: SessionStats::default(),
            persisted_count: 0,
            active_ticket: None,
            journal_entries: Vec::new(),
            active_compounding_day: 1,
        }
    }

    /// Özel dosya yolları ile aktif bir kaydedici oluşturur.
    pub fn with_paths(csv_path: impl Into<PathBuf>, jsonl_path: impl Into<PathBuf>) -> Self {
        let csv_p: PathBuf = csv_path.into();
        let journal_p = csv_p
            .parent()
            .map(|p| p.join("compounding_journal.csv"))
            .unwrap_or_else(|| PathBuf::from(DEFAULT_COMPOUNDING_JOURNAL_PATH));
        let shadow_p = csv_p
            .parent()
            .map(|p| p.join("shadow_outcomes.csv"))
            .unwrap_or_else(|| PathBuf::from(DEFAULT_SHADOW_OUTCOMES_PATH));
        Self {
            enabled: true,
            csv_path: csv_p,
            jsonl_path: jsonl_path.into(),
            compounding_journal_path: journal_p,
            shadow_outcomes_path: shadow_p,
            stats: SessionStats::default(),
            persisted_count: 0,
            active_ticket: None,
            journal_entries: Vec::new(),
            active_compounding_day: 1,
        }
    }

    /// `[w]` tuşu ile disk kaydını açıp kapatır ve güncel durumu döndürür.
    pub fn toggle(&mut self) -> bool {
        self.enabled = !self.enabled;
        self.enabled
    }

    /// Faz 25: Tamamlanan bir `GuidedSniperTicket` işlemini `KellyCompoundingVault` kasasına işler,
    /// `CompoundingJournalEntry` üretir ve kayıt aktifse `logs/compounding_journal.csv` dosyasına yazar.
    pub fn finalize_closed_ticket(
        &mut self,
        ticket: &GuidedSniperTicket,
        vault: &mut KellyCompoundingVault,
        timestamp: &str,
    ) -> Result<CompoundingJournalEntry> {
        let close_reason = ticket
            .close_reason
            .unwrap_or(TicketCloseReason::ManualClose);
        let equity_before_usd = vault.current_equity_usd;
        let total_net_pnl_usd = ticket.total_net_pnl_usd();

        // Faz 31 & Faz 35: Dolmadan seken kaçan fırsatlar (UnfilledMissedMove) ve hayalet likidite vetoları (PhantomLiquiditySpoofPull) kasanın kazanma/kayıp istatistiklerini kirletmez!
        if close_reason != TicketCloseReason::UnfilledMissedMove
            && close_reason != TicketCloseReason::PhantomLiquiditySpoofPull
        {
            vault.record_trade_outcome(total_net_pnl_usd);
        }

        let equity_after_usd = vault.current_equity_usd;
        let growth_pct = vault.total_growth_pct();
        let progress_2x_pct =
            calculate_2x_compound_progress_pct(vault.initial_equity_usd, equity_after_usd);

        let entry = CompoundingJournalEntry {
            timestamp: timestamp.to_string(),
            day: self.active_compounding_day.clamp(1, vault.target_days_2x),
            exchange: ticket.exchange.clone(),
            symbol: ticket.symbol.clone(),
            direction: ticket.direction,
            entry_price: ticket.entry_price,
            initial_stop: ticket.initial_stop_loss,
            tp1_price: ticket.tp1_price,
            tp2_price: ticket.tp2_price,
            close_reason,
            position_size_usd: ticket.position_size_usd,
            tp1_locked_net_usd: ticket.tp1_realized_net_usd,
            tp2_net_usd: ticket.tp2_realized_net_usd,
            total_net_pnl_usd,
            equity_before_usd,
            equity_after_usd,
            growth_pct,
            progress_2x_pct,
        };

        if self.journal_entries.len() >= 100 {
            self.journal_entries.remove(0);
        }
        self.journal_entries.push(entry.clone());

        if self.enabled {
            self.append_compounding_journal(&entry)?;
        }

        Ok(entry)
    }

    /// Faz 31: Canlı işlem akışı (`trade_price`, `trade_notional_usd`, `current_support_depth_usd`, `now_ms`)
    /// ile aktif işlem biletinin kuyruk ve fiyat durumunu günceller;
    /// pozisyon kapandıysa otomatik olarak kasaya ve `logs/compounding_journal.csv` günlüğüne işler.
    pub fn on_trade_tick_ticket(
        &mut self,
        symbol: &str,
        trade_price: f64,
        trade_notional_usd: f64,
        current_support_depth_usd: f64,
        now_ms: u64,
        vault: &mut KellyCompoundingVault,
        timestamp: &str,
    ) -> Option<CompoundingJournalEntry> {
        self.on_trade_tick_ticket_with_depth(
            symbol,
            trade_price,
            trade_notional_usd,
            current_support_depth_usd,
            now_ms,
            &[],
            vault,
            timestamp,
        )
    }

    /// Faz 33.1: Canlı işlem akışı ve derinlik kademeleri (`exit_levels`) ile VWAP bazlı bilet takibi.
    pub fn on_trade_tick_ticket_with_depth(
        &mut self,
        symbol: &str,
        trade_price: f64,
        trade_notional_usd: f64,
        current_support_depth_usd: f64,
        now_ms: u64,
        exit_levels: &[PriceLevel],
        vault: &mut KellyCompoundingVault,
        timestamp: &str,
    ) -> Option<CompoundingJournalEntry> {
        let should_finalize = if let Some(ticket) = self.active_ticket.as_mut() {
            if !ticket.symbol.eq_ignore_ascii_case(symbol) {
                return None;
            }
            ticket
                .on_trade_tick_with_depth(
                    trade_price,
                    trade_notional_usd,
                    current_support_depth_usd,
                    now_ms,
                    exit_levels,
                )
                .is_some()
        } else {
            false
        };

        if should_finalize {
            if let Some(closed_ticket) = self.active_ticket.take() {
                return self
                    .finalize_closed_ticket(&closed_ticket, vault, timestamp)
                    .ok();
            }
        }
        None
    }

    /// Faz 35.1: Canlı derinlik güncellemesi (`current_level_depth_usd`, `now_ms`) ile kuyruktaki limit emrin hayalet likidite iptallerini denetler.
    pub fn on_depth_tick_ticket(
        &mut self,
        symbol: &str,
        current_level_depth_usd: f64,
        now_ms: u64,
        vault: &mut KellyCompoundingVault,
        timestamp: &str,
    ) -> Option<CompoundingJournalEntry> {
        let should_finalize = if let Some(ticket) = self.active_ticket.as_mut() {
            if !ticket.symbol.eq_ignore_ascii_case(symbol) {
                return None;
            }
            ticket.on_depth_tick(current_level_depth_usd, now_ms).is_some()
        } else {
            false
        };

        if should_finalize {
            if let Some(closed_ticket) = self.active_ticket.take() {
                return self
                    .finalize_closed_ticket(&closed_ticket, vault, timestamp)
                    .ok();
            }
        }
        None
    }

    /// Faz 25: Canlı fiyat (`mark_price`) ile aktif işlem biletini günceller;
    /// pozisyon kapandıysa otomatik olarak kasaya ve `logs/compounding_journal.csv` günlüğüne işler.
    pub fn on_price_tick_ticket(
        &mut self,
        symbol: &str,
        mark_price: f64,
        vault: &mut KellyCompoundingVault,
        timestamp: &str,
    ) -> Option<CompoundingJournalEntry> {
        self.on_trade_tick_ticket(symbol, mark_price, 0.0, 0.0, 0, vault, timestamp)
    }

    fn append_compounding_journal(&self, entry: &CompoundingJournalEntry) -> Result<()> {
        if let Some(parent) = self.compounding_journal_path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }

        let needs_header = !self.compounding_journal_path.exists()
            || fs::metadata(&self.compounding_journal_path)
                .map(|m| m.len() == 0)
                .unwrap_or(true);

        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.compounding_journal_path)
            .context("compounding_journal.csv dosyası açılamadı")?;

        if needs_header {
            file.write_all(COMPOUNDING_JOURNAL_HEADER.as_bytes())?;
        }
        let row = entry.to_csv_row();
        file.write_all(row.as_bytes())?;
        Ok(())
    }

    /// Vadeleri dolmuş gölge sinyal sonuçlarını kayıt aktifse `logs/shadow_outcomes.csv` dosyasına ekler.
    pub fn record_shadow_outcomes(
        &self,
        exchange: &str,
        symbol: &str,
        outcomes: &[ShadowOutcome],
        logged_at: &str,
    ) -> Result<()> {
        if !self.enabled || outcomes.is_empty() {
            return Ok(());
        }
        if let Some(parent) = self.shadow_outcomes_path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let needs_header = fs::metadata(&self.shadow_outcomes_path)
            .map(|m| m.len() == 0)
            .unwrap_or(true);

        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.shadow_outcomes_path)
            .context("shadow_outcomes.csv dosyası açılamadı")?;

        let mut buf = String::new();
        if needs_header {
            buf.push_str(SHADOW_OUTCOMES_HEADER);
        }
        for outcome in outcomes {
            buf.push_str(&shadow_outcome_csv_row(logged_at, exchange, symbol, outcome));
        }
        file.write_all(buf.as_bytes())?;
        Ok(())
    }

    /// Yakalanan bir anomaliyi oturum istatistiklerine işler ve kayıt aktifse CSV + JSONL dosyalarına yazar.
    pub fn record(&mut self, exchange: &str, symbol: &str, record: &AnomalyRecord) -> Result<()> {
        self.stats.record_anomaly(record);

        if !self.enabled {
            return Ok(());
        }

        let entry = PersistedAnomalyEntry::from_record(exchange, symbol, record);
        self.append_csv(&entry, &record.kind.headline())?;
        self.append_jsonl(&entry)?;
        self.persisted_count += 1;
        Ok(())
    }

    /// Varsayılan `jsonl_path` dosyasından geçmiş anomali kayıtlarını geri yükler (Replay).
    pub fn load_replay(&self) -> Result<Vec<AnomalyRecord>> {
        Self::load_replay_from_path(&self.jsonl_path)
    }

    /// Belirtilen JSONL dosyasından geçmiş anomali kayıtlarını okuyup `Vec<AnomalyRecord>` döndürür.
    pub fn load_replay_from_path(path: impl AsRef<Path>) -> Result<Vec<AnomalyRecord>> {
        let path_ref = path.as_ref();
        let file = fs::File::open(path_ref).with_context(|| {
            format!(
                "Replay dosyası bulunamadı veya açılamadı: {}",
                path_ref.display()
            )
        })?;
        let reader = BufReader::new(file);
        let mut records = Vec::new();

        for line_res in reader.lines() {
            let line = line_res?;
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Ok(entry) = serde_json::from_str::<PersistedAnomalyEntry>(trimmed) {
                records.push(entry.to_anomaly_record());
            }
        }

        Ok(records)
    }

    fn append_csv(&self, entry: &PersistedAnomalyEntry, headline: &str) -> Result<()> {
        if let Some(parent) = self.csv_path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }

        let needs_header = !self.csv_path.exists()
            || fs::metadata(&self.csv_path)
                .map(|m| m.len() == 0)
                .unwrap_or(true);

        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.csv_path)
            .context("CSV anomali dosyası açılamadı")?;

        if needs_header {
            file.write_all(CSV_HEADER.as_bytes())?;
        }
        let row = entry.to_csv_row(headline);
        file.write_all(row.as_bytes())?;
        Ok(())
    }

    fn append_jsonl(&self, entry: &PersistedAnomalyEntry) -> Result<()> {
        if let Some(parent) = self.jsonl_path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }

        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.jsonl_path)
            .context("JSONL anomali dosyası açılamadı")?;

        let serialized = serde_json::to_string(entry)?;
        writeln!(file, "{serialized}")?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detector::WhaleSignatureKind;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn test_shadow_outcomes_resolve_after_60s_and_persist_to_csv() {
        use crate::detector::ShadowAlphaEngine;

        let mut engine = ShadowAlphaEngine::new();
        // Sürtünme = 5 bps komisyon + 2 bps kayma = 7 bps
        engine.on_anomaly_signal(
            &AnomalyKind::ObiShift {
                previous_obi: -0.5,
                current_obi: 0.6,
            },
            Some(100.0),
            0.0,
            0,
        );
        engine.on_price_tick(100.10, 5_000);
        engine.on_price_tick(99.90, 30_000);
        assert!(engine.drain_completed_outcomes().is_empty());
        engine.on_price_tick(100.20, 60_000);

        let outcomes = engine.drain_completed_outcomes();
        assert_eq!(outcomes.len(), 1);
        assert!(engine.pending_trades.is_empty());
        assert!(engine.drain_completed_outcomes().is_empty());

        let unique_suffix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let temp_dir =
            std::env::temp_dir().join(format!("spoofhound_shadow_test_{unique_suffix}"));
        let mut recorder = AnomalyRecorder::with_paths(
            temp_dir.join("anomalies.csv"),
            temp_dir.join("anomalies.jsonl"),
        );
        recorder
            .record_shadow_outcomes("BINANCE", "BTCUSDT", &outcomes, "12:00:00.000")
            .unwrap();
        recorder
            .record_shadow_outcomes("BINANCE", "BTCUSDT", &outcomes, "12:00:01.000")
            .unwrap();

        let content = fs::read_to_string(&recorder.shadow_outcomes_path).unwrap();
        let lines: Vec<&str> = content.lines().collect();
        assert_eq!(lines.len(), 3, "başlık bir kez yazılmalı");
        assert!(lines[0].starts_with("logged_at,entry_ms,exchange,symbol,signal"));
        assert_eq!(
            lines[1],
            "12:00:00.000,0,BINANCE,BTCUSDT,OBI_SHIFT,LONG,100.000000,7.00,10.00,3.00,-10.00,-17.00,20.00,13.00"
        );

        // Kayıt kapalıyken diske hiçbir şey yazılmaz
        recorder.enabled = false;
        recorder
            .record_shadow_outcomes("BINANCE", "BTCUSDT", &outcomes, "12:00:02.000")
            .unwrap();
        let after = fs::read_to_string(&recorder.shadow_outcomes_path).unwrap();
        assert_eq!(after.lines().count(), 3);

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_recorder_persists_csv_and_jsonl_and_replays_accurately() {
        let unique_suffix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let temp_dir = std::env::temp_dir().join(format!("spoofhound_test_{unique_suffix}"));
        let csv_path = temp_dir.join("anomalies.csv");
        let jsonl_path = temp_dir.join("anomalies.jsonl");

        let mut recorder = AnomalyRecorder::with_paths(&csv_path, &jsonl_path);

        let spoof_record = AnomalyRecord {
            timestamp: "01:02:11.402".to_string(),
            kind: AnomalyKind::Spoof {
                side: Side::Ask,
                price: 68_445.0,
                pulled_qty: 142.5,
                notional_usd: 9_753_412.5,
                duration_ms: 320,
                fill_rate_pct: 0.0,
            },
            fingerprint: Some(WhaleFingerprint {
                signature: WhaleSignatureKind::HftMarketMaker,
                confidence_pct: 92,
                cancel_to_fill_ratio: 80.0,
                spread_offset_bps: 4.2,
                size_variance_norm: 0.05,
            }),
        };
        let iceberg_record = AnomalyRecord {
            timestamp: "01:01:45.110".to_string(),
            kind: AnomalyKind::Iceberg {
                side: Side::Bid,
                price: 68_439.5,
                visible_qty: 2.1,
                executed_qty: 38.4,
            },
            fingerprint: None,
        };

        recorder
            .record("BINANCE", "BTCUSDT", &spoof_record)
            .expect("Spoof kaydı diske yazılmalı");
        recorder
            .record("BYBIT", "BTCUSDT", &iceberg_record)
            .expect("Iceberg kaydı diske yazılmalı");

        assert_eq!(recorder.persisted_count, 2);
        assert_eq!(recorder.stats.spoof_count, 1);
        assert_eq!(recorder.stats.iceberg_count, 1);
        assert!(recorder.stats.total_spoof_usd > 9_700_000.0);

        // CSV dosyasının başlık ve 2 veri satırı içerdiğini doğrula
        let csv_content = fs::read_to_string(&csv_path).expect("CSV okunabilmeli");
        assert!(csv_content.starts_with("timestamp,exchange,symbol,anomaly_type"));
        assert_eq!(csv_content.lines().count(), 3);

        // JSONL dosyasından Replay ile geri yükle ve orijinal kayıtlarla birebir eşleştiğini doğrula
        let replayed = recorder
            .load_replay()
            .expect("JSONL Replay okuması başarılı olmalı");
        assert_eq!(replayed.len(), 2);
        assert_eq!(replayed[0], spoof_record);
        assert_eq!(replayed[1], iceberg_record);

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_csv_quote_escaping_and_obi_shift_roundtrip() {
        let obi_record = AnomalyRecord {
            timestamp: "02:15:00.100".to_string(),
            kind: AnomalyKind::ObiShift {
                previous_obi: 0.52,
                current_obi: -0.68,
            },
            fingerprint: None,
        };
        let entry = PersistedAnomalyEntry::from_record("OKX", "SOLUSDT", &obi_record);
        assert_eq!(entry.anomaly_type, "OBI_SHIFT");
        assert_eq!(entry.to_anomaly_record(), obi_record);

        let csv_row = entry.to_csv_row(r#"⚖️ ANİ "OBI" KAYMASI, TEST"#);
        assert!(
            csv_row.contains(r#""⚖️ ANİ ""OBI"" KAYMASI; TEST""#),
            "CSV çift tırnak ve virgül kaçırma (escaping) kurallarına uymalı"
        );
    }

    #[test]
    fn test_guided_sniper_ticket_scale_out_tp1_breakeven_and_compounding_journal_csv() {
        let unique_suffix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let temp_dir = std::env::temp_dir().join(format!("spoofhound_journal_test_{unique_suffix}"));
        let csv_path = temp_dir.join("anomalies.csv");
        let jsonl_path = temp_dir.join("anomalies.jsonl");

        let mut recorder = AnomalyRecorder::with_paths(&csv_path, &jsonl_path);
        recorder.active_compounding_day = 18;
        let mut vault = KellyCompoundingVault::new(100.0);

        // Senaryo 1: TP1 (%50) alınır, ardından fiyat geri dönüp Breakeven Stop olur -> Kâr zarara dönmez!
        let mut ticket1 = GuidedSniperTicket::new(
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
        );
        // Sadece iğne değmesi (fill_buffer_bps = 2.5 bps -> tetik ~68,417.10) henüz TP1'i doldurmamalı!
        assert_eq!(ticket1.on_price_tick(68_400.0), None);
        assert_eq!(ticket1.stage, SniperTicketStage::Stage1FullPosition);

        // Kuyruk korumalı TP1 tetiği geçildiğinde %50 kâr kilitlenmeli ve stop Giriş+Komisyon (Breakeven) olmalı!
        assert_eq!(ticket1.on_price_tick(68_425.0), None);
        assert_eq!(ticket1.stage, SniperTicketStage::Stage2ScaleOutBreakeven);
        assert!((ticket1.remaining_fraction - 0.5).abs() < 1e-6);
        assert!(ticket1.tp1_realized_net_usd > 0.70);
        assert!(ticket1.active_stop_loss > ticket1.entry_price);

        // Fiyat geri dönüp Giriş+Komisyon (Breakeven) seviyesine çarptığında kalan %50 $0.00 zararla kapanmalı!
        let reason1 = ticket1.on_price_tick(ticket1.breakeven_stop_price - 1.0);
        assert_eq!(
            reason1,
            Some(TicketCloseReason::Tp1LockedThenBreakevenStop)
        );
        assert_eq!(ticket1.tp2_realized_net_usd, 0.0);
        assert!(
            ticket1.total_net_pnl_usd() > 0.70,
            "TP1'de kilitlenen %50 kâr geri dönüşte %100 korunmalı!"
        );

        let entry1 = recorder
            .finalize_closed_ticket(&ticket1, &mut vault, "12:10:00.000")
            .expect("Bileşik kasa günlüğüne yazılmalı");
        assert!(entry1.equity_after_usd > 100.70);

        // Senaryo 2: 60 günlük 2x eğrisi rozeti doğrulaması ($100.00 -> $128.40 = +%28.4, %36 2x Hedef)
        vault.current_equity_usd = 128.40;
        let banner = format_compounding_curve_banner(&vault, 18);
        assert_eq!(
            banner,
            "💰 Kasa: $100.00 ──► $128.40 (+%28.4) │ 2x Hedef: %36 Tamamlandı (Gün 18/60)"
        );

        let journal_csv = fs::read_to_string(&recorder.compounding_journal_path)
            .expect("compounding_journal.csv okunabilmeli");
        assert!(journal_csv.starts_with("timestamp,day,exchange,symbol,direction"));
        assert!(journal_csv.contains("TP1_LOCKED_BREAKEVEN_SAVED"));

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_queue_position_tracker_fifo_depletion_and_unfilled_missed_move() {
        let mut tracker = QueuePositionTracker::new(Side::Bid, 68_000.0, 15_000.0, 1_000);
        assert_eq!(tracker.status, QueueOrderStatus::PendingInQueue);
        assert_eq!(tracker.remaining_queue_ahead_usd, 15_000.0);
        assert_eq!(tracker.queue_depletion_pct(), 0.0);

        // 1. Kısmi erime: 5.000$ trade gelir, 10.000$ kalır (%33.3 erime)
        let status = tracker.on_trade(68_000.0, 5_000.0, 1_100);
        assert_eq!(status, QueueOrderStatus::PendingInQueue);
        assert_eq!(tracker.remaining_queue_ahead_usd, 10_000.0);
        assert!((tracker.queue_depletion_pct() - 33.333).abs() < 0.1);
        assert!(tracker.badge_str().contains("33.3"));

        // 2. Tam erime: 10.000$ trade gelir, sıra tamamen biter ve DOLAR!
        let status = tracker.on_trade(67_999.0, 10_000.0, 1_200);
        assert_eq!(status, QueueOrderStatus::Filled);
        assert_eq!(tracker.remaining_queue_ahead_usd, 0.0);
        assert_eq!(tracker.queue_depletion_pct(), 100.0);
        assert_eq!(tracker.fill_timestamp_ms, Some(1_200));
        assert!(tracker.badge_str().contains("DOLDU"));

        // 3. Sekme / Kaçan Fırsat Testi: Emir dolmadan fiyat >= 8.0 bps sekerse FOMO iptali
        let mut bounce_tracker = QueuePositionTracker::new(Side::Bid, 68_000.0, 20_000.0, 2_000);
        // Sadece 5.000$ erir
        bounce_tracker.on_trade(68_000.0, 5_000.0, 2_100);
        assert_eq!(bounce_tracker.status, QueueOrderStatus::PendingInQueue);

        // Fiyat 68,060.0'a fırlar (8.82 bps > 8.0 bps)
        let status = bounce_tracker.on_trade(68_060.0, 10_000.0, 2_200);
        assert_eq!(status, QueueOrderStatus::UnfilledMissedMove);
        assert!(bounce_tracker.badge_str().contains("DOLMADI"));
    }

    #[test]
    fn test_adverse_selection_evacuation_within_500ms_window() {
        let mut ticket = GuidedSniperTicket::new(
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
        .with_queue_ahead(10_000.0, 100_000.0, 1_000);

        assert_eq!(ticket.stage, SniperTicketStage::PendingLimitQueue);

        // t=1,100ms: 10.000$ trade ile emir dolar!
        let reason = ticket.on_trade_tick(68_000.0, 10_000.0, 100_000.0, 1_100);
        assert_eq!(reason, None);
        assert_eq!(ticket.stage, SniperTicketStage::Stage1FullPosition);

        // t=1,300ms (dolumdan 200ms sonra, < 500ms penceresi):
        // Tahtadaki destek derinliği 100.000$'dan 25.000$'a çöker (%75 çöküş >= %70 eşiği)!
        let evac_reason = ticket.on_trade_tick(68_000.0, 1_000.0, 25_000.0, 1_300);
        assert_eq!(
            evac_reason,
            Some(TicketCloseReason::AdverseSelectionEvacuation)
        );
        assert_eq!(ticket.stage, SniperTicketStage::Closed);
        // Zarar sadece komisyon çizik maliyetidir (-0.21$), tam stop kaybı (-0.88$+) DEĞİLDİR!
        assert!(ticket.total_net_pnl_usd() < 0.0);
        assert!(ticket.total_net_pnl_usd() > -0.50);

        // Pencere sonrası (>500ms) tahta çöküşünün ALK tahliyesini tetiklemediğini doğrula
        let mut ticket2 = GuidedSniperTicket::new(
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

        ticket2.on_trade_tick(68_000.0, 5_000.0, 100_000.0, 1_050);
        assert_eq!(ticket2.stage, SniperTicketStage::Stage1FullPosition);

        // t=1,600ms (dolumdan 550ms sonra > 500ms penceresi)
        let post_window_reason = ticket2.on_trade_tick(68_010.0, 2_000.0, 10_000.0, 1_600);
        assert_eq!(post_window_reason, None);
        assert_eq!(ticket2.stage, SniperTicketStage::Stage1FullPosition);
    }

    #[test]
    fn test_unfilled_missed_move_preserves_compounding_vault() {
        let mut recorder = AnomalyRecorder::new();
        let mut vault = KellyCompoundingVault::new(100.0);

        let mut ticket = GuidedSniperTicket::new(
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
        .with_queue_ahead(10_000.0, 50_000.0, 1_000);

        // Fiyat dolmadan yukarı kaçar (68,060 >= 8 bps)
        let reason = ticket.on_trade_tick(68_060.0, 2_000.0, 50_000.0, 1_050);
        assert_eq!(reason, Some(TicketCloseReason::UnfilledMissedMove));
        assert_eq!(ticket.total_net_pnl_usd(), 0.0);

        let entry = recorder
            .finalize_closed_ticket(&ticket, &mut vault, "12:00:00")
            .unwrap();

        assert_eq!(entry.close_reason, TicketCloseReason::UnfilledMissedMove);
        assert_eq!(entry.total_net_pnl_usd, 0.0);
        assert_eq!(vault.current_equity_usd, 100.0);
        assert_eq!(vault.total_trades, 0, "Dolmayan emir işlem sayısını artırmamalı!");
    }

    #[test]
    fn test_realized_slippage_engine_vwap_and_thin_depth_penalty() {
        let engine = RealizedSlippageEngine::new(3, 5.0);

        // 1. Long Çıkışı (Satış): Tahtadaki en iyi 3 Alış (Bid) kademesini tüketir
        let bids = vec![
            PriceLevel {
                price: 68_000.0,
                quantity: 4_000.0 / 68_000.0,
                notional_usd: 4_000.0,
                is_whale_wall: false,
            },
            PriceLevel {
                price: 67_990.0,
                quantity: 4_000.0 / 67_990.0,
                notional_usd: 4_000.0,
                is_whale_wall: false,
            },
            PriceLevel {
                price: 67_980.0,
                quantity: 4_000.0 / 67_980.0,
                notional_usd: 4_000.0,
                is_whale_wall: false,
            },
        ];

        // $10,000 pozisyon çıkışı: $4k @ 68,000 + $4k @ 67,990 + $2k @ 67,980
        // Toplam = (4000*68000 + 4000*67990 + 2000*67980) / 10000 = 67,992.00
        let res_long = engine.calculate_vwap_execution(Side::Bid, 68_000.0, 10_000.0, &bids);
        assert!(res_long.fully_absorbed_by_top_levels);
        assert!((res_long.vwap_price - 67_992.0).abs() < 1e-4);
        let expected_slippage_bps = ((68_000.0 - 67_992.0) / 68_000.0) * 10_000.0;
        assert!((res_long.slippage_bps - expected_slippage_bps).abs() < 1e-4);

        // 2. Sığ Tahta Testi: İlk 3 kademede sadece $5,000 derinlik var, kalan $5,000 tahtanın derinine kayar (5 bps ceza)
        let thin_bids = vec![
            PriceLevel {
                price: 68_000.0,
                quantity: 3_000.0 / 68_000.0,
                notional_usd: 3_000.0,
                is_whale_wall: false,
            },
            PriceLevel {
                price: 67_990.0,
                quantity: 2_000.0 / 67_990.0,
                notional_usd: 2_000.0,
                is_whale_wall: false,
            },
        ];
        let res_thin = engine.calculate_vwap_execution(Side::Bid, 68_000.0, 10_000.0, &thin_bids);
        assert!(!res_thin.fully_absorbed_by_top_levels);
        assert!(res_thin.vwap_price < 67_990.0);
        assert!(res_thin.slippage_bps > expected_slippage_bps);

        // 3. Short Çıkışı (Alış): Tahtadaki en iyi 3 Satış (Ask) kademesini tüketir
        let asks = vec![
            PriceLevel {
                price: 68_000.0,
                quantity: 3_000.0 / 68_000.0,
                notional_usd: 3_000.0,
                is_whale_wall: false,
            },
            PriceLevel {
                price: 68_010.0,
                quantity: 3_000.0 / 68_010.0,
                notional_usd: 3_000.0,
                is_whale_wall: false,
            },
        ];
        let res_short = engine.calculate_vwap_execution(Side::Ask, 68_000.0, 6_000.0, &asks);
        assert!(res_short.fully_absorbed_by_top_levels);
        assert!((res_short.vwap_price - 68_005.0).abs() < 1e-4);
        assert!((res_short.slippage_bps - (5.0 / 68_000.0 * 10_000.0)).abs() < 1e-4);
    }

    #[test]
    fn test_guided_sniper_ticket_stop_loss_realized_slippage_vwap_execution() {
        let mut ticket = GuidedSniperTicket::new(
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
        );

        // Derinlik kademeleri: Stop-Loss (67,800.0) seviyesinde tahta sığ, fiyat kademeleri aşağı kayıyor
        let exit_bids = vec![
            PriceLevel {
                price: 67_800.0,
                quantity: 100.0 / 67_800.0,
                notional_usd: 100.0,
                is_whale_wall: false,
            },
            PriceLevel {
                price: 67_780.0,
                quantity: 100.0 / 67_780.0,
                notional_usd: 100.0,
                is_whale_wall: false,
            },
            PriceLevel {
                price: 67_760.0,
                quantity: 100.0 / 67_760.0,
                notional_usd: 100.0,
                is_whale_wall: false,
            },
        ];

        // Fiyat stop tetiğine çarptığında ($300 pozisyon: $100 @ 67800 + $100 @ 67780 + $100 @ 67760 = VWAP 67,780.0)
        let reason = ticket.on_trade_tick_with_depth(67_800.0, 50.0, 10_000.0, 1_100, &exit_bids);
        assert_eq!(reason, Some(TicketCloseReason::InitialStopLossHit));
        assert!(ticket.last_realized_slippage_bps > 2.5);

        // Nominal $67,800'den çıkışa göre kayma nedeniyle reel zarar daha büyüktür
        let nominal_loss = ticket.calc_slice_net_pnl_usd(67_800.0, 300.0);
        assert!(ticket.tp2_realized_net_usd < nominal_loss);
    }

    /// `start` fiyatından `step` aralıklı, her biri `notional_usd` olan 10 kademe.
    fn ladder_levels(start: f64, step: f64, notional_usd: f64) -> Vec<PriceLevel> {
        (0..10)
            .map(|i| {
                let price = start + step * i as f64;
                PriceLevel {
                    price,
                    quantity: notional_usd / price,
                    notional_usd,
                    is_whale_wall: false,
                }
            })
            .collect()
    }

    #[test]
    fn test_ticket_stop_exit_fills_behind_cascade_but_tp_exit_does_not() {
        let new_ticket = || {
            GuidedSniperTicket::new(
                "BINANCE", "BTCUSDT", Side::Bid, 68_000.0, 67_800.0, 68_400.0, 68_800.0, 300.0,
                7.0, 1_000,
            )
        };
        // Stop @ 67,800: altında $5 aralıklı, her biri $1,000 olan 10 Bid kademesi
        let stop_bids = ladder_levels(67_800.0, -5.0, 1_000.0);

        // Normal rejim: şelale ilk 3 kademeyi yer, $300 emir 67,785'te dolar
        let mut normal = new_ticket();
        let reason = normal.on_trade_tick_with_depth(67_800.0, 50.0, 0.0, 1_100, &stop_bids);
        assert_eq!(reason, Some(TicketCloseReason::InitialStopLossHit));
        assert!((normal.last_cascade_ahead_usd - 3_000.0).abs() < 1e-6);
        let expected_bps = 15.0 / 67_800.0 * 10_000.0;
        assert!((normal.last_realized_slippage_bps - expected_bps).abs() < 1e-6);

        // Aleyhte baskın (2x): şelale 6 kademe yer, kayıp daha büyük
        let mut hostile = new_ticket();
        hostile.cascade_model.intensity = 2.0;
        hostile.on_trade_tick_with_depth(67_800.0, 50.0, 0.0, 1_100, &stop_bids);
        assert!(hostile.last_realized_slippage_bps > normal.last_realized_slippage_bps);
        assert!(hostile.tp2_realized_net_usd < normal.tp2_realized_net_usd);

        // TP1 limit çıkışı şelaleye girmez: ilk 3 kademe VWAP'ı ile kaymasız dolar
        let mut winner = new_ticket();
        let tp_bids = ladder_levels(68_400.0, -5.0, 1_000.0);
        let tp1_trigger = winner.tp1_fill_trigger_price();
        winner.on_trade_tick_with_depth(tp1_trigger, 50.0, 0.0, 1_200, &tp_bids);
        assert_eq!(winner.stage, SniperTicketStage::Stage2ScaleOutBreakeven);
        assert!(winner.last_realized_slippage_bps < 1e-9);
        assert_eq!(winner.last_cascade_ahead_usd, 0.0);
    }

    #[test]
    fn test_phantom_liquidity_cancel_ratio_and_spoof_veto() {
        let mut tracker = QueuePositionTracker::new(Side::Bid, 68_000.0, 10_000.0, 1_000);
        tracker.initial_support_depth_usd = 50_000.0;

        // 1. Durum: Sadece 500$ gerçek trade gerçekleşir
        let st1 = tracker.on_trade(68_000.0, 500.0, 1_050);
        assert_eq!(st1, QueueOrderStatus::PendingInQueue);
        assert_eq!(tracker.filled_by_trades_usd, 500.0);
        assert_eq!(tracker.cancelled_ahead_usd, 0.0);
        assert_eq!(tracker.cancel_ratio(), 0.0);

        // 2. Durum: Derinlik güncellemesi gelir; tahtadaki 50.000$'lık duvar 10.000$'a düşer (40.000$ erimiştir)
        // Bunun 500$'ı trade, kalan 39.500$'ı pasif iptaldir (Pull).
        // İptal oranı = 39,500 / 40,000 = %98.75 >= %70 eşiği -> Hayalet derinlik vetosu!
        let st2 = tracker.on_depth_update(10_000.0, 1_100);
        assert_eq!(st2, QueueOrderStatus::PhantomCancellationVeto);
        assert_eq!(tracker.cancelled_ahead_usd, 39_500.0);
        assert!(tracker.cancel_ratio() > 0.70);
        assert!(tracker.badge_str().contains("HAYALET DERİNLİK VETOSU"));

        // Bilet seviyesinde Hayalet Likidite iptali testi
        let mut ticket = GuidedSniperTicket::new(
            "BINANCE",
            "BTCUSDT",
            Side::Bid,
            68_000.0,
            67_800.0,
            68_400.0,
            68_800.0,
            200.0,
            7.0,
            1_000,
        )
        .with_queue_ahead(10_000.0, 50_000.0, 1_000);

        assert_eq!(ticket.stage, SniperTicketStage::PendingLimitQueue);

        // Derinlik güncellemesiyle hayalet duvar çekilirse bilet anında veto edilmeli
        let reason = ticket.on_depth_tick(8_000.0, 1_050);
        assert_eq!(reason, Some(TicketCloseReason::PhantomLiquiditySpoofPull));
        assert_eq!(ticket.stage, SniperTicketStage::Closed);
        assert_eq!(ticket.total_net_pnl_usd(), 0.0);

        // Kasayı kirletmemeli
        let mut vault = KellyCompoundingVault::new(100.0);
        let mut recorder = AnomalyRecorder::new();
        let entry = recorder
            .finalize_closed_ticket(&ticket, &mut vault, "12:00:00")
            .unwrap();
        assert_eq!(entry.close_reason, TicketCloseReason::PhantomLiquiditySpoofPull);
        assert_eq!(vault.total_trades, 0);
        assert_eq!(vault.current_equity_usd, 100.0);
    }

    #[test]
    fn test_micro_inventory_panic_bleed_ioc_vwap_execution() {
        let mut ticket = GuidedSniperTicket::new(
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

        // 1. Emir 5.000$ trade ile dolar
        let fill_reason = ticket.on_trade_tick(68_000.0, 5_000.0, 100_000.0, 1_050);
        assert_eq!(fill_reason, None);
        assert_eq!(ticket.stage, SniperTicketStage::Stage1FullPosition);

        // 2. Dolumdan 100ms sonra (<500ms) tahta desteği 100.000$'dan 15.000$'a çöker (%85 çöküş)
        // Karşı kademelerde çıkış derinliği (exit_bids):
        let exit_bids = vec![
            PriceLevel {
                price: 67_990.0,
                quantity: 100.0 / 67_990.0,
                notional_usd: 100.0,
                is_whale_wall: false,
            },
            PriceLevel {
                price: 67_970.0,
                quantity: 100.0 / 67_970.0,
                notional_usd: 100.0,
                is_whale_wall: false,
            },
            PriceLevel {
                price: 67_950.0,
                quantity: 100.0 / 67_950.0,
                notional_usd: 100.0,
                is_whale_wall: false,
            },
        ];

        let panic_reason = ticket.on_trade_tick_with_depth(
            68_000.0,
            100.0,
            15_000.0,
            1_150,
            &exit_bids,
        );

        assert_eq!(
            panic_reason,
            Some(TicketCloseReason::MicroInventoryPanicBleed)
        );
        assert_eq!(ticket.stage, SniperTicketStage::Closed);
        // VWAP = (100*67990 + 100*67970 + 100*67950) / 300 = 67,970.0
        // Kayma ve komisyon sonrası net zarar gerçekleşir, pozisyon askıda kalmaz
        assert!(ticket.last_realized_slippage_bps > 0.0);
        assert!(ticket.total_net_pnl_usd() < 0.0);

        // Kasaya işlenmeli (gerçekleşen mikro-zarar)
        let mut vault = KellyCompoundingVault::new(100.0);
        let mut recorder = AnomalyRecorder::new();
        let entry = recorder
            .finalize_closed_ticket(&ticket, &mut vault, "12:00:01")
            .unwrap();
        assert_eq!(entry.close_reason, TicketCloseReason::MicroInventoryPanicBleed);
        assert_eq!(vault.total_trades, 1);
        assert!(vault.current_equity_usd < 100.0);
    }
}

