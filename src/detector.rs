use std::collections::{BTreeMap, VecDeque};

use serde::{Deserialize, Serialize};

use chrono::Local;

use crate::orderbook::{BookSide, LevelChange, OrderedPrice, OrderBook, PriceLevel};

/// Spoofing tespiti için maksimum duvar ömrü (milisaniye).
/// Bu süreden daha kısa sürede iptal edilen balina duvarları Spoof adayıdır.
pub const DEFAULT_MAX_SPOOF_DURATION_MS: u64 = 5_000;

/// Spoofing tespiti için maksimum gerçekleşme (doluluk) oranı yüzdesi (`%`).
/// Örneğin `%5.0`'dan azı işlem görüp geri kalanı iptal edildiyse sahte duvardır.
pub const DEFAULT_MAX_SPOOF_FILL_RATE_PCT: f64 = 5.0;

/// Bir duvarın çekilmiş (pulled) sayılması için tepe miktarının en az yüzde kaçının silinmesi gerektiği.
const MIN_WALL_DROP_RATIO: f64 = 0.70;

/// Iceberg tespiti için gerçekleşen hacmin görünür derinliğe minimum oranı (çarpan).
pub const DEFAULT_ICEBERG_MULTIPLIER: f64 = 3.0;

/// Iceberg izleme penceresi süresi (milisaniye).
const ICEBERG_WINDOW_MS: u64 = 30_000;

/// Ani OBI kayması alarmı için minimum değişim miktarı (`|ΔOBI|`).
pub const DEFAULT_OBI_SHIFT_DELTA: f64 = 0.70;

/// OBI kayması izleme penceresi süresi (milisaniye).
const OBI_WINDOW_MS: u64 = 5_000;

/// OBI kayması tekrar alarmı için bekleme süresi (milisaniye).
const OBI_ALERT_COOLDOWN_MS: u64 = 3_000;

/// İzleme tablolarındaki (TrackedWall / IcebergState) eski kayıtları temizleme sınırı.
const MAX_TRACKED_LEVELS: usize = 1_000;
const STALE_LEVEL_TTL_MS: u64 = 60_000;

/// Spot mikro yapı rejimi (Faz 18) için tarihsel derinlik medyan penceresi kapasitesi.
const DEPTH_HISTORY_CAPACITY: usize = 128;

/// Anomali tetikli rejimlerin (Likidite Vakumu / Kurumsal Emilim) aktif kalma süresi (ms).
const REGIME_ACTIVE_TTL_MS: u64 = 8_000;

/// Gölge PnL motorunda aynı anda izlenebilecek maksimum açık sanal pozisyon sayısı.
const MAX_PENDING_SHADOW_TRADES: usize = 256;

/// Gölge Alfa (Shadow PnL) simülatöründe izlenen sinyal modelleri (Faz 20).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ShadowSignalCategory {
    Spoof,
    Iceberg,
    MarketSweep,
    ObiShift,
}

impl ShadowSignalCategory {
    pub const ALL: [ShadowSignalCategory; 4] = [
        ShadowSignalCategory::Spoof,
        ShadowSignalCategory::Iceberg,
        ShadowSignalCategory::MarketSweep,
        ShadowSignalCategory::ObiShift,
    ];

    pub fn index(self) -> usize {
        match self {
            ShadowSignalCategory::Spoof => 0,
            ShadowSignalCategory::Iceberg => 1,
            ShadowSignalCategory::MarketSweep => 2,
            ShadowSignalCategory::ObiShift => 3,
        }
    }

    pub fn label_tr(self) -> &'static str {
        match self {
            ShadowSignalCategory::Spoof => "👻 Whale Spoofing",
            ShadowSignalCategory::Iceberg => "🧊 Iceberg Gizli Emir",
            ShadowSignalCategory::MarketSweep => "💥 Whale Market Sweep",
            ShadowSignalCategory::ObiShift => "⚖️ Ani OBI Kayması",
        }
    }
}

/// Belirli bir vade (`5s`, `30s`, `60s`) için komisyon ve kayma öncesi/sonrası Alfa istatistikleri.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct HorizonStats {
    pub resolved_count: u64,
    pub gross_wins: u64,
    pub net_wins: u64,
    pub cumulative_gross_bps: f64,
    pub cumulative_net_bps: f64,
    pub cumulative_net_usd: f64,
}

impl HorizonStats {
    pub fn record(&mut self, gross_bps: f64, net_bps: f64, net_usd: f64) {
        self.resolved_count = self.resolved_count.saturating_add(1);
        if gross_bps > 0.0 {
            self.gross_wins = self.gross_wins.saturating_add(1);
        }
        if net_bps > 0.0 {
            self.net_wins = self.net_wins.saturating_add(1);
        }
        self.cumulative_gross_bps += gross_bps;
        self.cumulative_net_bps += net_bps;
        self.cumulative_net_usd += net_usd;
    }

    pub fn gross_win_rate_pct(&self) -> f64 {
        if self.resolved_count == 0 {
            0.0
        } else {
            (self.gross_wins as f64 / self.resolved_count as f64) * 100.0
        }
    }

    pub fn net_win_rate_pct(&self) -> f64 {
        if self.resolved_count == 0 {
            0.0
        } else {
            (self.net_wins as f64 / self.resolved_count as f64) * 100.0
        }
    }

    pub fn avg_net_alpha_bps(&self) -> f64 {
        if self.resolved_count == 0 {
            0.0
        } else {
            self.cumulative_net_bps / (self.resolved_count as f64)
        }
    }
}

/// Sinyal modeli bazında (`Spoof`, `Iceberg`, `MarketSweep`, `ObiShift`) net Alfa performansı.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CategoryAlphaStats {
    pub total_signals: u64,
    pub resolved_signals: u64,
    pub gross_wins: u64,
    pub net_wins: u64,
    pub cumulative_net_bps: f64,
    pub cumulative_net_usd: f64,
}

impl CategoryAlphaStats {
    pub fn net_win_rate_pct(&self) -> f64 {
        if self.resolved_signals == 0 {
            0.0
        } else {
            (self.net_wins as f64 / self.resolved_signals as f64) * 100.0
        }
    }

    pub fn avg_net_bps(&self) -> f64 {
        if self.resolved_signals == 0 {
            0.0
        } else {
            self.cumulative_net_bps / (self.resolved_signals as f64)
        }
    }
}

/// Vadesi (`5s`, `30s`, `60s`) dolmayı bekleyen açık gölge pozisyon.
#[derive(Debug, Clone, PartialEq)]
pub struct PendingShadowTrade {
    pub category: ShadowSignalCategory,
    /// `1`: Long (Yükseliş beklentisi), `-1`: Short (Düşüş beklentisi)
    pub direction: i8,
    pub entry_price: f64,
    pub entry_ms: u64,
    /// Toplam sürtünme cezası (`taker_fee_bps + slippage_bps`)
    pub friction_bps: f64,
    pub resolved_5s: Option<f64>,
    pub resolved_30s: Option<f64>,
    pub resolved_60s: Option<f64>,
}

/// Üç vadesi (`5s`, `30s`, `60s`) da dolmuş, diske yazılmaya hazır gölge sinyal sonucu.
/// `net_*` değerleri komisyon + kayma düşülmüş getiridir; brüt getiri = `net + friction_bps`.
#[derive(Debug, Clone, PartialEq)]
pub struct ShadowOutcome {
    pub category: ShadowSignalCategory,
    pub direction: i8,
    pub entry_price: f64,
    pub entry_ms: u64,
    pub friction_bps: f64,
    pub net_5s_bps: f64,
    pub net_30s_bps: f64,
    pub net_60s_bps: f64,
}

/// Diske yazılmayı bekleyen tamamlanmış sonuç kuyruğunun üst sınırı.
const MAX_COMPLETED_SHADOW_OUTCOMES: usize = 256;

/// Gerçekçi Komisyon (Taker Fee) ve Kayma (Slippage) Cezalı Gölge PnL ve Alfa Motoru (Faz 20).
///
/// Kağıt üstü yanılsamaları ("Paper Trading Fantasy") önlemek için her sinyale
/// en az `5.0 bps` (%0.05) borsa Taker komisyonu ve anlık spread/derinlik bazlı
/// `1-2 kademe` (`>= 1.5 bps`) kayma cezası yansıtır.
#[derive(Debug, Clone)]
pub struct ShadowAlphaEngine {
    /// Sanal işlem başına varsayılan pozisyon büyüklüğü (USD, varsayılan: `$10,000`)
    pub notional_per_trade_usd: f64,
    /// Borsa Taker komisyon cezası (baz puan, varsayılan: `5.0 bps` = `%0.05`)
    pub taker_fee_bps: f64,
    /// Minimum kayma (slippage) cezası (baz puan, varsayılan: `2.0 bps`)
    pub base_slippage_bps: f64,
    /// Açılan toplam sinyal sayısı
    pub total_signals: u64,
    /// Vadesi beklenen sanal işlemler
    pub pending_trades: VecDeque<PendingShadowTrade>,
    /// 5 saniyelik vade performansı
    pub horizon_5s: HorizonStats,
    /// 30 saniyelik vade performansı
    pub horizon_30s: HorizonStats,
    /// 60 saniyelik vade performansı
    pub horizon_60s: HorizonStats,
    /// Sinyal kategorisi bazında performans (`Spoof`, `Iceberg`, `Sweep`, `ObiShift`)
    pub category_stats: [CategoryAlphaStats; 4],
    /// Üç vadesi de dolan ve `logs/shadow_outcomes.csv` dosyasına yazılmayı bekleyen sonuçlar
    pub completed_outcomes: VecDeque<ShadowOutcome>,
}

impl Default for ShadowAlphaEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl ShadowAlphaEngine {
    pub fn new() -> Self {
        Self {
            notional_per_trade_usd: 10_000.0,
            taker_fee_bps: 5.0,
            base_slippage_bps: 2.0,
            total_signals: 0,
            pending_trades: VecDeque::with_capacity(MAX_PENDING_SHADOW_TRADES),
            horizon_5s: HorizonStats::default(),
            horizon_30s: HorizonStats::default(),
            horizon_60s: HorizonStats::default(),
            category_stats: [CategoryAlphaStats::default(); 4],
            completed_outcomes: VecDeque::new(),
        }
    }

    /// Tamamlanan sinyal sonuçlarını kuyruktan alır (diske yazmak için).
    pub fn drain_completed_outcomes(&mut self) -> Vec<ShadowOutcome> {
        self.completed_outcomes.drain(..).collect()
    }

    /// Tüm gölge PnL istatistiklerini ve bekleyen pozisyonları sıfırlar.
    pub fn reset(&mut self) {
        self.total_signals = 0;
        self.pending_trades.clear();
        self.completed_outcomes.clear();
        self.horizon_5s = HorizonStats::default();
        self.horizon_30s = HorizonStats::default();
        self.horizon_60s = HorizonStats::default();
        self.category_stats = [CategoryAlphaStats::default(); 4];
    }

    /// Bir anomaliden teorik işlem yönünü (`1` = Long, `-1` = Short), kategorisini ve referans fiyatını çıkarır:
    /// - **Ask Spoof kalkışı** (Sahte satış duvarı çekildi) $\rightarrow$ **Long (`+1`)**
    /// - **Bid Spoof kalkışı** (Sahte alış duvarı çekildi) $\rightarrow$ **Short (`-1`)**
    /// - **Bid Iceberg** (Gizli kurumsal alıcı) $\rightarrow$ **Long (`+1`)**
    /// - **Ask Iceberg** (Gizli kurumsal satıcı) $\rightarrow$ **Short (`-1`)**
    /// - **Bid Market Sweep** (Agresif alım baskını) $\rightarrow$ **Long (`+1`)**
    /// - **Ask Market Sweep** (Agresif satış baskını) $\rightarrow$ **Short (`-1`)**
    /// - **OBI Shift** $\rightarrow$ Yeni OBI işaretine göre **Long (`+1`)** veya **Short (`-1`)**
    pub fn extract_signal_spec(kind: &AnomalyKind) -> (ShadowSignalCategory, i8, f64) {
        match kind {
            AnomalyKind::Spoof { side, price, .. } => {
                let dir = match side {
                    Side::Ask => 1,
                    Side::Bid => -1,
                };
                (ShadowSignalCategory::Spoof, dir, *price)
            }
            AnomalyKind::Iceberg { side, price, .. } => {
                let dir = match side {
                    Side::Bid => 1,
                    Side::Ask => -1,
                };
                (ShadowSignalCategory::Iceberg, dir, *price)
            }
            AnomalyKind::MarketSweep {
                side, price_end, ..
            } => {
                let dir = match side {
                    Side::Bid => 1,
                    Side::Ask => -1,
                };
                (ShadowSignalCategory::MarketSweep, dir, *price_end)
            }
            AnomalyKind::ObiShift { current_obi, .. } => {
                let dir = if *current_obi >= 0.0 { 1 } else { -1 };
                (ShadowSignalCategory::ObiShift, dir, 0.0)
            }
        }
    }

    /// Tespit edilen anomali için komisyon (`>= 5 bps`) ve kayma (`1-2 kademe`) cezalı yeni gölge pozisyon açar.
    pub fn on_anomaly_signal(
        &mut self,
        kind: &AnomalyKind,
        mid_price: Option<f64>,
        spread_bps: f64,
        now_ms: u64,
    ) {
        let (category, direction, fallback_price) = Self::extract_signal_spec(kind);
        let entry_price = mid_price.unwrap_or(fallback_price);
        if !entry_price.is_finite() || entry_price <= 0.0 {
            return;
        }

        let slippage_bps = (self.base_slippage_bps + spread_bps.max(0.0) * 0.5).clamp(1.5, 15.0);
        let friction_bps = self.taker_fee_bps.max(5.0) + slippage_bps;

        self.total_signals = self.total_signals.saturating_add(1);
        let cat_idx = category.index();
        self.category_stats[cat_idx].total_signals =
            self.category_stats[cat_idx].total_signals.saturating_add(1);

        if self.pending_trades.len() >= MAX_PENDING_SHADOW_TRADES {
            self.pending_trades.pop_front();
        }
        self.pending_trades.push_back(PendingShadowTrade {
            category,
            direction,
            entry_price,
            entry_ms: now_ms,
            friction_bps,
            resolved_5s: None,
            resolved_30s: None,
            resolved_60s: None,
        });
    }

    /// Canlı fiyat güncellendikçe açık gölge pozisyonların `5s`, `30s` ve `60s` vadelerini değerlendirir.
    pub fn on_price_tick(&mut self, current_price: f64, now_ms: u64) {
        if !current_price.is_finite() || current_price <= 0.0 {
            return;
        }

        for trade in &mut self.pending_trades {
            let elapsed_ms = now_ms.saturating_sub(trade.entry_ms);
            let raw_return_bps = ((current_price - trade.entry_price) / trade.entry_price)
                * 10_000.0
                * (trade.direction as f64);
            let net_bps = raw_return_bps - trade.friction_bps;
            let net_usd = self.notional_per_trade_usd * (net_bps / 10_000.0);

            if trade.resolved_5s.is_none() && elapsed_ms >= 5_000 {
                trade.resolved_5s = Some(net_bps);
                self.horizon_5s.record(raw_return_bps, net_bps, net_usd);

                // Kategori istatistiklerini ilk kesinleşen vadede güncelle
                let cat = &mut self.category_stats[trade.category.index()];
                cat.resolved_signals = cat.resolved_signals.saturating_add(1);
                if raw_return_bps > 0.0 {
                    cat.gross_wins = cat.gross_wins.saturating_add(1);
                }
                if net_bps > 0.0 {
                    cat.net_wins = cat.net_wins.saturating_add(1);
                }
                cat.cumulative_net_bps += net_bps;
                cat.cumulative_net_usd += net_usd;
            }

            if trade.resolved_30s.is_none() && elapsed_ms >= 30_000 {
                trade.resolved_30s = Some(net_bps);
                self.horizon_30s.record(raw_return_bps, net_bps, net_usd);
            }

            if trade.resolved_60s.is_none() && elapsed_ms >= 60_000 {
                trade.resolved_60s = Some(net_bps);
                self.horizon_60s.record(raw_return_bps, net_bps, net_usd);

                if let (Some(net_5s_bps), Some(net_30s_bps)) =
                    (trade.resolved_5s, trade.resolved_30s)
                {
                    if self.completed_outcomes.len() >= MAX_COMPLETED_SHADOW_OUTCOMES {
                        self.completed_outcomes.pop_front();
                    }
                    self.completed_outcomes.push_back(ShadowOutcome {
                        category: trade.category,
                        direction: trade.direction,
                        entry_price: trade.entry_price,
                        entry_ms: trade.entry_ms,
                        friction_bps: trade.friction_bps,
                        net_5s_bps,
                        net_30s_bps,
                        net_60s_bps: net_bps,
                    });
                }
            }
        }

        self.pending_trades
            .retain(|t| t.resolved_60s.is_none() && now_ms.saturating_sub(t.entry_ms) <= 120_000);
    }

    /// Özet karne için en olgun aktif vadeyi (`30s` -> `5s` -> `60s`) döndürür.
    pub fn primary_horizon(&self) -> &HorizonStats {
        if self.horizon_30s.resolved_count > 0 {
            &self.horizon_30s
        } else if self.horizon_5s.resolved_count > 0 {
            &self.horizon_5s
        } else {
            &self.horizon_60s
        }
    }

    /// Çözümlenmiş sinyaller arasında en yüksek Net İsabet Oranına (ve Net Alfa'ya) sahip modeli döndürür.
    pub fn best_signal_model(&self) -> Option<(ShadowSignalCategory, CategoryAlphaStats)> {
        ShadowSignalCategory::ALL
            .into_iter()
            .map(|cat| (cat, self.category_stats[cat.index()]))
            .filter(|(_, st)| st.resolved_signals > 0)
            .max_by(|(_, a), (_, b)| {
                a.net_win_rate_pct()
                    .partial_cmp(&b.net_win_rate_pct())
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| {
                        a.avg_net_bps()
                            .partial_cmp(&b.avg_net_bps())
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
            })
    }
}

/// Spot Piyasa Mikro Yapı Rejimi Sınıflandırması (Faz 18).
///
/// Vadeli piyasa verisi (Open Interest / Funding) olmadan "Short Squeeze" yanılgısına
/// düşmeyen, doğrudan Spot L2 derinlik + CVD + Iceberg/Sweep dinamiklerine dayalı kuant modeli.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpotRegimeKind {
    /// 💥 LİKİDİTE VAKUMU & BASKIN (Vacuum Cascade):
    /// Pasif kaleler çekilirken veya kademeler boşalırken agresif emirlerin tahtayı süpürmesi.
    VacuumCascade { side: Side },
    /// 🛡️ GİZLİ KURUMSAL EMİLİM (Institutional Absorption):
    /// Yüksek agresif alım/satım hacmine rağmen gizli arz/talep bloğunun fiyatı tutması (Boğa/Ayı Tuzağı riski).
    InstitutionalAbsorption { side: Side },
    /// 🕳️ ANİ DERİNLİK ÇÖKMESİ (Flash Thinning):
    /// İlk 10 kademedeki toplam derinliğin tarihsel medyanın %25 altına inmesi (Aşırı kayma riski).
    FlashThinning { depth_ratio_pct: u8 },
    /// ⚖️ DENGELİ PİYASA YAPICILIĞI (Two-Sided Consolidation):
    /// OBI ve CVD'nin nötr bantta dengelendiği stabil piyasa yapıcılığı rejimi.
    TwoSidedConsolidation,
}

impl Default for SpotRegimeKind {
    fn default() -> Self {
        SpotRegimeKind::TwoSidedConsolidation
    }
}

/// Spot mikro yapı rejiminin anlık ölçüm özeti ve UI rozet üreticisi (Faz 18).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpotRegimeState {
    pub kind: SpotRegimeKind,
    pub updated_at_ms: u64,
    pub top10_depth_usd: f64,
    pub median_depth_usd: f64,
    pub obi: f64,
    pub buy_ratio_pct: f64,
}

impl Default for SpotRegimeState {
    fn default() -> Self {
        Self {
            kind: SpotRegimeKind::TwoSidedConsolidation,
            updated_at_ms: 0,
            top10_depth_usd: 0.0,
            median_depth_usd: 0.0,
            obi: 0.0,
            buy_ratio_pct: 50.0,
        }
    }
}

impl SpotRegimeState {
    /// Sol panelin üst başlığında gösterilecek dikkat çekici canlı rejim rozetini üretir.
    pub fn badge(&self) -> String {
        match self.kind {
            SpotRegimeKind::VacuumCascade { side: Side::Bid } => {
                "[ REJİM: 💥 LİKİDİTE VAKUMU (Alım Baskını) ]".to_string()
            }
            SpotRegimeKind::VacuumCascade { side: Side::Ask } => {
                "[ REJİM: 💥 LİKİDİTE VAKUMU (Satış Baskını) ]".to_string()
            }
            SpotRegimeKind::InstitutionalAbsorption { side: Side::Ask } => {
                "[ REJİM: 🛡️ GİZLİ EMİLİM (Dirençte Satış) ]".to_string()
            }
            SpotRegimeKind::InstitutionalAbsorption { side: Side::Bid } => {
                "[ REJİM: 🛡️ GİZLİ EMİLİM (Destekte Alış) ]".to_string()
            }
            SpotRegimeKind::FlashThinning { depth_ratio_pct } => {
                format!("[ REJİM: 🕳️ ANİ DERİNLİK ÇÖKMESİ (%{depth_ratio_pct} Medyan) ]")
            }
            SpotRegimeKind::TwoSidedConsolidation => {
                "[ REJİM: ⚖️ DENGELİ PİYASA YAPICILIĞI ]".to_string()
            }
        }
    }
}

/// Faz 21: 5-Faktörlü Kurumsal Konfluens Puan Dağılımı (`0..=100`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ConfluenceBreakdown {
    /// 1. Manipülasyon Kanıtı (`+30p`): Karşı tarafta `👻 Spoof` duvarı çekilmesi veya aynı yönde `🧊 Iceberg` emilimi.
    pub manipulation_pts: u8,
    /// 2. Agresif Akış Onayı (`+25p`): `💥 Market Sweep` veya 60s `CVD` alıcı/satıcı oranının >= %65 olması.
    pub flow_pts: u8,
    /// 3. Doğrulanmış Kale Zırhı (`+20p`): En az `10+ saniye` hayatta kalmış ve kısmi işlem görmüş kurumsal kale.
    pub fortress_pts: u8,
    /// 4. Çapraz Borsa Öncülüğü (`+15p`): Faz 17 `Lead-Lag` öncü borsasının yönü onaylaması.
    pub lead_lag_pts: u8,
    /// 5. Mikro Yapı Rejimi Uyumu (`+10p`): Faz 18 rejiminin `💥 Likidite Vakumu` veya `🛡️ Gizli Emilim` olması.
    pub regime_pts: u8,
}

impl ConfluenceBreakdown {
    pub fn total_score(&self) -> u8 {
        self.manipulation_pts
            .saturating_add(self.flow_pts)
            .saturating_add(self.fortress_pts)
            .saturating_add(self.lead_lag_pts)
            .saturating_add(self.regime_pts)
            .min(100)
    }
}

/// Faz 21: Sniper İşlem Planı Durumu (`🔥 A+ SNIPER SETUP`, `⛔ ÖNÜ KAPALI VETO`, `⏳ İZLENİYOR`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SniperPlanStatus {
    /// Skor >= 80/100 ve komisyon + kayma sonrası Net R:R >= 2.0 (`🔥 A+ SNIPER SETUP`)
    ActiveAPlus,
    /// Karşı likidite kalesi çok yakın veya komisyon-kayma erozyonu yüksek olduğu için Net R:R < 2.0 (`⛔ ÖNÜ KAPALI (Düşük R:R) — GİRME`)
    VetoedLowRr,
    /// Faz 37.2: Beklenen tutma süresindeki fonlama maliyeti net kârın `%20`'sinden fazlasını yiyor (`⛔ FONLAMA MALİYETİ — GİRME`)
    VetoedFundingDrag,
    /// Skor henüz < 80/100 (konfluens bekleniyor)
    Monitoring,
}

/// Faz 21: Çoklu Faktör Konfluens ve Anti-Stop-Hunt `A+` Sniper İşlem Planı.
#[derive(Debug, Clone, PartialEq)]
pub struct SniperTradePlan {
    /// İşlem yönü (`Side::Bid` = `LONG`, `Side::Ask` = `SHORT`)
    pub direction: Side,
    /// 5 faktörlü toplam konviksiyon skoru (`0..=100`)
    pub score: u8,
    /// Faktör bazlı puan kırılımı
    pub breakdown: ConfluenceBreakdown,
    /// Plan durumu (`ActiveAPlus`, `VetoedLowRr`, `Monitoring`)
    pub status: SniperPlanStatus,
    /// Önerilen giriş fiyatı (En iyi Ask/Bid veya orta fiyat)
    pub entry_price: f64,
    /// Mikro-volatilite (`2.5 * sigma_micro`) tamponlu kale arkası Stop-Loss fiyatı
    pub stop_loss_price: f64,
    /// Giriş ile Stop-Loss arasındaki baz puan mesafesi
    pub stop_distance_bps: f64,
    /// Hesaplanan anlık mikro-volatilite ($\sigma_{\text{micro}}$, bps)
    pub sigma_micro_bps: f64,
    /// 1. Kâr Al hedefi (`TP1` — ara likidite boşluğu)
    pub tp1_price: f64,
    /// 2. Kâr Al hedefi (`TP2` — karşı kalenin `2 tick` önü / Liquidity Void)
    pub tp2_price: f64,
    /// Karşı kalenin `2 tick` önüne kadar olan gerçekçi Risk:Ödül oranı (`R:R`)
    pub net_rr: f64,
    /// Faz 37.1: Stop anında beklenen kayma (bps): `max(1.5σ, 10 kademe şelale tahmini)`
    pub expected_stop_slippage_bps: f64,
    /// Faz 37.2: Beklenen tutma süresi boyunca ödenecek fonlama maliyeti (bps)
    pub funding_drag_bps: f64,
    /// Faz 37.2: Hedefe ulaşmak için tahmin edilen pozisyon tutma süresi (ms)
    pub expected_hold_ms: u64,
    /// Stop-Loss zırhı olarak kullanılan doğrulanmış kalenin fiyatı
    pub armor_wall_price: Option<f64>,
    /// Zırh kalesinin tahtada hayatta kalma süresi (ms)
    pub armor_wall_age_ms: u64,
    /// Karşı taraftaki engelleyici direnç/destek kalesinin fiyatı
    pub opposing_wall_price: Option<f64>,
    /// Planın güncellendiği zaman damgası (ms)
    pub updated_at_ms: u64,
}

impl SniperTradePlan {
    /// Kurulumun hem `Skor >= 80/100` hem de `Net R:R >= 2.0` şartını sağlayıp sağlamadığını döndürür.
    pub fn is_a_plus(&self) -> bool {
        self.score >= 80 && self.net_rr >= 2.0 && self.status == SniperPlanStatus::ActiveAPlus
    }

    /// Düşük net R:R (`< 2.0`) veya fonlama maliyeti nedeniyle işlemin veto edilip edilmediğini döndürür.
    pub fn is_vetoed(&self) -> bool {
        matches!(
            self.status,
            SniperPlanStatus::VetoedLowRr | SniperPlanStatus::VetoedFundingDrag
        )
    }

    /// İşlem yönü etiketini (`LONG` veya `SHORT`) döndürür.
    pub fn direction_label(&self) -> &'static str {
        match self.direction {
            Side::Bid => "LONG",
            Side::Ask => "SHORT",
        }
    }
}

/// Faz 37.1: Stop şelalesi simülasyonunun kaç kademe derine bakacağı.
pub const CASCADE_DEPTH_LEVELS: usize = 10;

/// Faz 37.1: Kaskad Likidasyon Kayma Çarpanı (`CascadeSlippageMultiplier`).
///
/// Stop seviyesine gelindiğinde yalnız bizim emrimiz tetiklenmez: aynı bölgeye yığılmış
/// diğer stoplar ve tasfiyeler de piyasa emriyle aynı yöne vurur. Bu model, bizim emrimizden
/// önce tahtayı yiyen bir "şelale hacmi" (`cascade_ahead_usd`) varsayar ve emrimizi bu hacmin
/// arkasından ilk 10 kademede doldurur. Şelale hacmi = ilk 3 kademe derinliği × `base_cascade_ratio`
/// × `intensity`; `intensity` canlı rejime göre artar (aleyhte vakum/baskın, ani derinlik çökmesi).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CascadeSlippageMultiplier {
    /// Simüle edilecek maksimum kademe sayısı (varsayılan: `10`)
    pub max_depth_levels: usize,
    /// Normal rejimde şelalenin ilk 3 kademe derinliğine oranı (varsayılan: `1.0`)
    pub base_cascade_ratio: f64,
    /// Canlı rejim çarpanı (`1.0` normal, `1.5` ani derinlik çökmesi, `2.0` aleyhte baskın)
    pub intensity: f64,
    /// 10 kademe de tükenirse kalan hacme uygulanan ek kayma cezası (bps, varsayılan: `15.0`)
    pub thin_book_penalty_bps: f64,
}

impl Default for CascadeSlippageMultiplier {
    fn default() -> Self {
        Self {
            max_depth_levels: CASCADE_DEPTH_LEVELS,
            base_cascade_ratio: 1.0,
            intensity: 1.0,
            thin_book_penalty_bps: 15.0,
        }
    }
}

/// Faz 37.1: Şelale altında gerçekleşen stop çıkışı sonucu.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CascadeExecutionResult {
    /// Emrimizin gerçekleşen ağırlıklı ortalama çıkış fiyatı
    pub vwap_price: f64,
    /// Stop tetik fiyatına göre kayma (bps, `>= 0`)
    pub slippage_bps: f64,
    /// Emrimizden önce tahtayı yiyen tahmini stop/tasfiye hacmi (USD)
    pub cascade_ahead_usd: f64,
    /// Şelale + emrimiz tarafından tüketilen kademe sayısı
    pub levels_consumed: usize,
    /// Emrimiz 10 kademe içinde tamamen dolduysa `true`
    pub fully_absorbed: bool,
}

impl CascadeSlippageMultiplier {
    pub fn new(max_depth_levels: usize, base_cascade_ratio: f64, thin_book_penalty_bps: f64) -> Self {
        Self {
            max_depth_levels: max_depth_levels.max(1),
            base_cascade_ratio: base_cascade_ratio.max(0.0),
            intensity: 1.0,
            thin_book_penalty_bps: thin_book_penalty_bps.max(0.0),
        }
    }

    /// Canlı rejim çarpanını ayarlar (`0.0..=5.0`).
    pub fn with_intensity(mut self, intensity: f64) -> Self {
        self.intensity = if intensity.is_finite() {
            intensity.clamp(0.0, 5.0)
        } else {
            1.0
        };
        self
    }

    /// Mevcut mikro yapı rejimine göre şelale şiddetini döndürür:
    /// pozisyonun aleyhine süren vakum/baskın `2.0`, ani derinlik çökmesi `1.5`, diğerleri `1.0`.
    pub fn intensity_for_regime(regime: SpotRegimeKind, position_direction: Side) -> f64 {
        match regime {
            SpotRegimeKind::VacuumCascade { side } if side != position_direction => 2.0,
            SpotRegimeKind::FlashThinning { .. } => 1.5,
            _ => 1.0,
        }
    }

    /// Emrimizden önce tahtayı yiyecek tahmini stop/tasfiye hacmi (USD).
    pub fn estimated_cascade_ahead_usd(&self, levels: &[PriceLevel]) -> f64 {
        let top3: f64 = levels
            .iter()
            .filter(|l| l.price > 0.0 && l.notional_usd > 0.0)
            .take(3)
            .map(|l| l.notional_usd)
            .sum();
        top3 * self.base_cascade_ratio * self.intensity
    }

    /// Stop tetiklendiğinde emrimizin şelalenin arkasından ilk 10 kademede dolumunu simüle eder.
    /// `levels`: çıkış tarafı, en iyi fiyattan başlayarak (Long için Bid, Short için Ask).
    pub fn simulate_stop_exit(
        &self,
        position_direction: Side,
        trigger_price: f64,
        our_notional_usd: f64,
        levels: &[PriceLevel],
    ) -> CascadeExecutionResult {
        let passthrough = CascadeExecutionResult {
            vwap_price: trigger_price,
            slippage_bps: 0.0,
            cascade_ahead_usd: 0.0,
            levels_consumed: 0,
            fully_absorbed: true,
        };
        if !trigger_price.is_finite() || trigger_price <= 0.0 || our_notional_usd <= 0.0 {
            return passthrough;
        }

        let book: Vec<&PriceLevel> = levels
            .iter()
            .filter(|l| l.price > 0.0 && l.notional_usd > 0.0)
            .take(self.max_depth_levels)
            .collect();
        if book.is_empty() {
            return passthrough;
        }

        let cascade_ahead_usd = self.estimated_cascade_ahead_usd(levels);
        let mut cascade_left = cascade_ahead_usd;
        let mut remaining = our_notional_usd;
        let mut weighted_sum = 0.0;
        let mut filled = 0.0;
        let mut levels_consumed = 0usize;
        let mut last_price = trigger_price;

        for level in book {
            last_price = level.price;
            levels_consumed += 1;
            let mut available = level.notional_usd;
            if cascade_left > 0.0 {
                let eaten = cascade_left.min(available);
                cascade_left -= eaten;
                available -= eaten;
            }
            if available <= 1e-9 {
                continue;
            }
            let slice = remaining.min(available);
            weighted_sum += level.price * slice;
            filled += slice;
            remaining -= slice;
            if remaining <= 1e-6 {
                break;
            }
        }

        let fully_absorbed = remaining <= 1e-6;
        if !fully_absorbed {
            let penalty = self.thin_book_penalty_bps / 10_000.0;
            let penalized_price = match position_direction {
                Side::Bid => last_price * (1.0 - penalty),
                Side::Ask => last_price * (1.0 + penalty),
            };
            weighted_sum += penalized_price * remaining;
            filled += remaining;
        }

        let vwap_price = if filled > 1e-9 {
            weighted_sum / filled
        } else {
            trigger_price
        };
        let slippage_bps = match position_direction {
            Side::Bid => (trigger_price - vwap_price) / trigger_price * 10_000.0,
            Side::Ask => (vwap_price - trigger_price) / trigger_price * 10_000.0,
        };

        CascadeExecutionResult {
            vwap_price,
            slippage_bps: slippage_bps.max(0.0),
            cascade_ahead_usd,
            levels_consumed,
            fully_absorbed,
        }
    }
}

/// Faz 37.2: Vadeli işlem fonlama ödeme aralığı (8 saat).
pub const FUNDING_INTERVAL_MS: u64 = 8 * 60 * 60 * 1_000;

/// Faz 37.2: Fonlama maliyeti değerlendirmesi.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FundingDragAssessment {
    /// Güncel fonlama oranı (8 saatlik, işaretli, bps). Pozitif: Long öder, Short alır.
    pub rate_bps: f64,
    /// Hedefe ulaşmak için tahmin edilen tutma süresi (ms)
    pub expected_hold_ms: u64,
    /// Bu sürede beklenen fonlama ödemesi sayısı (amortize)
    pub expected_settlements: f64,
    /// Pozisyonun ödeyeceği toplam fonlama maliyeti (bps, `>= 0`; alınan fonlama kâr sayılmaz)
    pub drag_bps: f64,
    /// Fonlamanın komisyon sonrası net kârdan yediği pay (`%`)
    pub profit_erosion_pct: f64,
    /// Fonlama, net kârın `max_profit_erosion_pct` oranından fazlasını yiyorsa `true`
    pub crushes_profit: bool,
    /// Güncel (bayat olmayan) fonlama verisi varsa `true`
    pub data_available: bool,
}

/// Faz 37.2: Saatlik Fonlama Maliyeti Amortismanı (`FundingDragDeduction`).
///
/// 8 saatlik fonlama oranını beklenen tutma süresine yayarak (amortisman) net R:R hesabından
/// peşinen düşer. Tutma süresi bir sonraki ödeme anını kesiyorsa en az bir tam ödeme sayılır.
/// Pozisyonun alacağı fonlama ise kâra eklenmez (oran ters dönebilir; temkinli varsayım).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FundingDragDeduction {
    /// Son okunan 8 saatlik fonlama oranı (oran olarak; `0.0001` = `%0.01`)
    pub funding_rate: Option<f64>,
    /// Borsanın bildirdiği bir sonraki fonlama ödeme zamanı (epoch ms)
    pub next_funding_time_ms: Option<u64>,
    /// Son güncelleme zamanı (ms)
    pub updated_at_ms: u64,
    /// Fonlama ödeme aralığı (varsayılan: `8 saat`)
    pub funding_interval_ms: u64,
    /// Bu süreden eski veri bayat sayılır (varsayılan: `15 dk`)
    pub stale_after_ms: u64,
    /// Tutma süresi tahmini için saatlik fiyat oynaklığı varsayımı (bps/√saat, varsayılan: `50`)
    pub hourly_volatility_bps: f64,
    /// Fonlamanın net kârdan yiyebileceği en yüksek pay (`%`, varsayılan: `20`)
    pub max_profit_erosion_pct: f64,
}

impl Default for FundingDragDeduction {
    fn default() -> Self {
        Self {
            funding_rate: None,
            next_funding_time_ms: None,
            updated_at_ms: 0,
            funding_interval_ms: FUNDING_INTERVAL_MS,
            stale_after_ms: 15 * 60 * 1_000,
            hourly_volatility_bps: 50.0,
            max_profit_erosion_pct: 20.0,
        }
    }
}

impl FundingDragDeduction {
    /// Ağdan gelen güncel fonlama oranını kaydeder.
    pub fn update(&mut self, funding_rate: f64, next_funding_time_ms: Option<u64>, now_ms: u64) {
        if !funding_rate.is_finite() {
            return;
        }
        self.funding_rate = Some(funding_rate);
        self.next_funding_time_ms = next_funding_time_ms.filter(|&t| t > 0);
        self.updated_at_ms = now_ms;
    }

    /// Parite değişiminde eski fonlama verisini siler.
    pub fn clear(&mut self) {
        self.funding_rate = None;
        self.next_funding_time_ms = None;
        self.updated_at_ms = 0;
    }

    /// Bayat değilse güncel fonlama oranını döndürür.
    pub fn fresh_rate(&self, now_ms: u64) -> Option<f64> {
        self.funding_rate
            .filter(|_| now_ms.saturating_sub(self.updated_at_ms) <= self.stale_after_ms)
    }

    /// Hedef mesafesinden (`raw_reward_bps`) beklenen tutma süresini tahmin eder (rastgele yürüyüş):
    /// `saat ≈ (hedef_bps / saatlik_oynaklık_bps)²`, 15 dk ile 24 saat arasına sıkıştırılır.
    pub fn estimate_hold_ms(&self, raw_reward_bps: f64) -> u64 {
        let vol = self.hourly_volatility_bps.max(1.0);
        let hours = (raw_reward_bps.max(0.0) / vol).powi(2).clamp(0.25, 24.0);
        (hours * 3_600_000.0) as u64
    }

    /// Tutma süresi boyunca beklenen fonlama ödemesi sayısı:
    /// `max(tutma / 8 saat, tutma süresinin kestiği ödeme anı sayısı)`.
    pub fn expected_settlements(&self, now_ms: u64, hold_ms: u64) -> f64 {
        let interval = self.funding_interval_ms.max(1);
        let amortized = hold_ms as f64 / interval as f64;
        let crossed = match self.next_funding_time_ms {
            Some(mut next) => {
                if next <= now_ms {
                    let behind = now_ms - next;
                    next += (behind / interval + 1) * interval;
                }
                let exit_ms = now_ms.saturating_add(hold_ms);
                if exit_ms >= next {
                    1 + (exit_ms - next) / interval
                } else {
                    0
                }
            }
            None => 0,
        };
        amortized.max(crossed as f64)
    }

    /// Bir işlem için fonlama maliyetini değerlendirir.
    /// `net_reward_before_funding_bps`: komisyonlar düşülmüş, fonlama düşülmemiş hedef kârı.
    pub fn assess(
        &self,
        direction: Side,
        raw_reward_bps: f64,
        net_reward_before_funding_bps: f64,
        now_ms: u64,
    ) -> FundingDragAssessment {
        let expected_hold_ms = self.estimate_hold_ms(raw_reward_bps);
        let Some(rate) = self.fresh_rate(now_ms) else {
            return FundingDragAssessment {
                expected_hold_ms,
                ..FundingDragAssessment::default()
            };
        };

        let rate_bps = rate * 10_000.0;
        let pays = match direction {
            Side::Bid => rate_bps > 0.0,
            Side::Ask => rate_bps < 0.0,
        };
        let expected_settlements = self.expected_settlements(now_ms, expected_hold_ms);
        let drag_bps = if pays {
            rate_bps.abs() * expected_settlements
        } else {
            0.0
        };
        let profit_erosion_pct = if net_reward_before_funding_bps > 1e-9 {
            drag_bps / net_reward_before_funding_bps * 100.0
        } else if drag_bps > 0.0 {
            100.0
        } else {
            0.0
        };

        FundingDragAssessment {
            rate_bps,
            expected_hold_ms,
            expected_settlements,
            drag_bps,
            profit_erosion_pct,
            crushes_profit: drag_bps > 0.0 && profit_erosion_pct >= self.max_profit_erosion_pct,
            data_available: true,
        }
    }
}

/// Faz 22: Günlük kasa durumu (`Aktif İşlem`, `✅ Günlük 2x Hedef Tamamlandı`, `🔒 Günlük Risk Şalteri Atıldı`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaultDailyState {
    /// Günlük kâr/zarar normal aralıkta (`-3.0% < Günlük PnL < +1.16%`)
    ActiveTrading,
    /// Günlük `+1.16%` - `+2.0%` bileşik büyüme hedefi tamamlandı (`✅ GÜNLÜK 2X BİLEŞİK HEDEF TAMAMLANDI (Kârı Koru)`)
    CompoundTargetReached,
    /// Faz 34.1: Günlük net zarar `-%2.5` sınırına veya üst üste 3 stopa ulaştı (`🔒 GÜNLÜK RİSK ŞALTERİ ATILDI (Revenge & Tilt Kalkanı)`)
    CircuitBreakerLocked,
}

impl VaultDailyState {
    /// TUI üzerinde gösterilecek günlük kasa durum etiketini döndürür.
    pub fn badge_tr(&self) -> &'static str {
        match self {
            VaultDailyState::ActiveTrading => "🟢 AKTİF İŞLEM MODU (Risk Kalkanı Açık)",
            VaultDailyState::CompoundTargetReached => {
                "✅ GÜNLÜK 2X BİLEŞİK HEDEF TAMAMLANDI (Kârı Koru)"
            }
            VaultDailyState::CircuitBreakerLocked => {
                "🔒 GÜNLÜK RİSK ŞALTERİ ATILDI (Revenge & Tilt Kalkanı)"
            }
        }
    }
}

/// Faz 22: Komisyon erozyonu filtresine göre önerilen emir icra tipi (`Taker` vs `📌 MAKER POST-ONLY`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum OrderExecutionMode {
    /// Gidiş-dönüş komisyon ve kayma maliyeti beklenen brüt kârın <= %20'si (Taker girişe uygun)
    TakerAllowed,
    /// Gidiş-dönüş komisyon/kayma beklenen brüt kârın > %20'sini erittiği için Taker reddedilir;
    /// sıfır/düşük komisyonlu pasif limit giriş fiyatı önerilir (`📌 MAKER (POST-ONLY) LİMİT EMİR KULLAN`).
    MakerPostOnly { limit_price: f64 },
}

impl OrderExecutionMode {
    /// İcra modunun TUI uyarı etiketini üretir.
    pub fn label_tr(&self) -> String {
        match self {
            OrderExecutionMode::TakerAllowed => {
                "⚡ TAKER GİRİŞ UYGUN (Komisyon Erozyonu <= %20)".to_string()
            }
            OrderExecutionMode::MakerPostOnly { limit_price } => format!(
                "📌 MAKER (POST-ONLY) LİMİT EMİR KULLAN (${:.2})",
                limit_price
            ),
        }
    }
}

/// Faz 22: Tek bir kurulum için hesaplanan Kaldıraç Tavanlı (`Max 3x`) Kesirli Kelly ve Komisyon Kalkanı özeti.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KellySizingAllocation {
    /// İşlem başı aktif risk yüzdesi (`%1.6` Zirve/Normal veya `%0.8` Anti-Martingale Yarı-Risk)
    pub risk_pct: f64,
    /// Dolar cinsinden maksimum stop bütçesi (`Kasa * risk_pct`)
    pub risk_budget_usd: f64,
    /// Kaldıraç tavanı uygulanmadan önceki ham pozisyon büyüklüğü (`Risk / Stop Mesafesi`)
    pub raw_unclamped_position_usd: f64,
    /// Sert kaldıraç tavanı (`Max 3x`) ve şalter sonrası izin verilen gerçek pozisyon büyüklüğü ($)
    pub position_size_usd: f64,
    /// Efektif kaldıraç çarpanı (`position_size_usd / current_equity_usd`, en fazla `3.0x`)
    pub effective_leverage: f64,
    /// Dar stop nedeniyle `Max 3x` kaldıraç tavanının devreye girip girmediği
    pub leverage_clamped: bool,
    /// Tahmini gidiş-dönüş Taker komisyonu + kayma maliyeti ($)
    pub roundtrip_taker_fee_usd: f64,
    /// Hedefe (`TP2`) ulaşıldığında beklenen brüt kâr ($)
    pub expected_gross_profit_usd: f64,
    /// Komisyonun beklenen brüt kâra oranı (`%`)
    pub fee_erosion_pct: f64,
    /// Komisyon erozyonu filtresi kararı (`TakerAllowed` veya `MakerPostOnly`)
    pub execution_mode: OrderExecutionMode,
    /// Güncel günlük şalter / hedef durumu
    pub daily_state: VaultDailyState,
    /// Faz 38.2: Kasanın 2x yörüngesine göre konumu
    pub compounding_pace: CompoundingPace,
    /// Faz 38.2: Yörünge konumuna göre uygulanan risk çarpanı
    pub pace_risk_multiplier: f64,
    /// Faz 38.2: Pozisyon borsa minimum emir büyüklüğünün altında kaldı (işlem açılmamalı)
    pub below_min_notional: bool,
}

/// Faz 38.1: Şalter kilidinin otomatik açılma koşullarının anlık durumu.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RegimeUnlockStatus {
    /// Kasa kilitli değil
    NotLocked,
    /// Kilit sonrası zorunlu soğuma süresi dolmadı (Revenge Trading kalkanı)
    CoolingDown { remaining_ms: u64 },
    /// Tarihsel volatilite medyanı için yeterli örnek yok
    WarmingUp { samples: usize, required: usize },
    /// Son dönem mikro-volatilite hâlâ tarihsel medyanın üstünde
    VolatilityElevated { recent_bps: f64, median_bps: f64 },
    /// Volatilite normale döndü ama dengeli piyasa (`TwoSidedConsolidation`) yeterince uzun sürmedi
    AwaitingConsolidation { calm_ms: u64, required_ms: u64 },
    /// Günlük otomatik kilit açma hakkı kullanıldı; kilit yeni güne kadar sürer
    DailyUnlockQuotaUsed,
    /// Koşullar sağlandı, kilit açıldı
    Unlocked,
}

impl RegimeUnlockStatus {
    /// TUI üzerinde gösterilecek kilit açma durum etiketini üretir.
    pub fn label_tr(&self) -> String {
        match self {
            RegimeUnlockStatus::NotLocked => "🟢 Kilit Yok".to_string(),
            RegimeUnlockStatus::CoolingDown { remaining_ms } => format!(
                "⏳ Soğuma Süresi: {} dk kaldı",
                remaining_ms.div_ceil(60_000)
            ),
            RegimeUnlockStatus::WarmingUp { samples, required } => format!(
                "📊 Volatilite Medyanı Isınıyor ({}/{} örnek)",
                samples, required
            ),
            RegimeUnlockStatus::VolatilityElevated {
                recent_bps,
                median_bps,
            } => format!(
                "🌪️ Volatilite Yüksek ({:.1} bps > Medyan {:.1} bps)",
                recent_bps, median_bps
            ),
            RegimeUnlockStatus::AwaitingConsolidation {
                calm_ms,
                required_ms,
            } => format!(
                "⚖️ Dengeli Piyasa Bekleniyor ({}/{} sn)",
                calm_ms / 1_000,
                required_ms / 1_000
            ),
            RegimeUnlockStatus::DailyUnlockQuotaUsed => {
                "🔒 Günlük Otomatik Açma Hakkı Kullanıldı (Yeni Güne Kadar Kilitli)".to_string()
            }
            RegimeUnlockStatus::Unlocked => {
                "🔓 Rejim Sönümlendi — Kilit Otomatik Açıldı (Deneme Modu)".to_string()
            }
        }
    }
}

/// Faz 38.1: Volatilite Sönümlenmesiyle Akıllı Kilit Açma (`RegimeDecayAutoUnlock`).
///
/// Günlük şalter kilidi yeni günü beklemek yerine şu koşulların hepsi sağlanınca açılır:
/// 1. Kilitten sonra en az `min_cooldown_ms` (30 dk) geçti (duygusal soğuma),
/// 2. Son 30 sn ortalama mikro-volatilite tarihsel medyanın en fazla %5 üstünde,
/// 3. Piyasa en az `required_calm_ms` (5 dk) kesintisiz `TwoSidedConsolidation` rejiminde,
/// 4. O gün daha önce otomatik açma yapılmadı (`max_auto_unlocks_per_day = 1`).
///
/// Tarihsel medyan yalnızca kasa kilitli DEĞİLKEN beslenir: kilit süresince süren bir
/// fırtına kendi kendini "yeni normal" ilan edip kilidi açamaz.
#[derive(Debug, Clone)]
pub struct RegimeDecayAutoUnlock {
    /// Kilitsiz dönemden 1 Hz mikro-volatilite örnekleri (bps) — tarihsel referans
    volatility_history_bps: VecDeque<f64>,
    /// Her zaman beslenen son dönem örnekleri (bps)
    recent_samples_bps: VecDeque<f64>,
    cached_median_bps: Option<f64>,
    last_sample_ms: Option<u64>,
    /// Örnekleme aralığı (`1_000` ms)
    pub sample_interval_ms: u64,
    /// Tarihsel medyan penceresi (`3_600` örnek = 1 saat)
    pub history_capacity: usize,
    /// Medyanın güvenilir sayılması için gereken en az örnek (`120` = 2 dk)
    pub min_history_samples: usize,
    /// "Son dönem" volatilite ortalaması için örnek sayısı (`30` = 30 sn)
    pub recent_window_samples: usize,
    /// Son dönem volatilitenin medyana göre izin verilen üst sınırı (`1.05` = %5 tolerans)
    pub median_tolerance: f64,
    /// Kilitten sonra zorunlu soğuma süresi (`30 dk`)
    pub min_cooldown_ms: u64,
    /// Gereken kesintisiz dengeli piyasa süresi (`5 dk`)
    pub required_calm_ms: u64,
    /// Günde en fazla otomatik açma sayısı (`1`)
    pub max_auto_unlocks_per_day: u32,
    /// Bugün yapılan otomatik açma sayısı
    pub auto_unlocks_today: u32,
    /// Son otomatik açmanın zaman damgası
    pub last_unlock_ms: Option<u64>,
    locked_since_ms: Option<u64>,
    calm_since_ms: Option<u64>,
    last_status: RegimeUnlockStatus,
}

impl Default for RegimeDecayAutoUnlock {
    fn default() -> Self {
        Self::new()
    }
}

impl RegimeDecayAutoUnlock {
    pub fn new() -> Self {
        Self {
            volatility_history_bps: VecDeque::with_capacity(3_600),
            recent_samples_bps: VecDeque::with_capacity(30),
            cached_median_bps: None,
            last_sample_ms: None,
            sample_interval_ms: 1_000,
            history_capacity: 3_600,
            min_history_samples: 120,
            recent_window_samples: 30,
            median_tolerance: 1.05,
            min_cooldown_ms: 30 * 60_000,
            required_calm_ms: 5 * 60_000,
            max_auto_unlocks_per_day: 1,
            auto_unlocks_today: 0,
            last_unlock_ms: None,
            locked_since_ms: None,
            calm_since_ms: None,
            last_status: RegimeUnlockStatus::NotLocked,
        }
    }

    /// Son değerlendirmenin durumunu döndürür.
    pub fn status(&self) -> RegimeUnlockStatus {
        self.last_status
    }

    /// Kilidin başladığı an (kilit yoksa `None`).
    pub fn locked_since_ms(&self) -> Option<u64> {
        self.locked_since_ms
    }

    /// Kilitsiz dönemin tarihsel mikro-volatilite medyanı (bps). Örnek yoksa `None`.
    pub fn median_volatility_bps(&self) -> Option<f64> {
        self.cached_median_bps
    }

    fn compute_median(samples: &VecDeque<f64>) -> Option<f64> {
        if samples.is_empty() {
            return None;
        }
        let mut sorted: Vec<f64> = samples.iter().copied().collect();
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let mid = sorted.len() / 2;
        Some(if sorted.len() % 2 == 0 {
            (sorted[mid - 1] + sorted[mid]) * 0.5
        } else {
            sorted[mid]
        })
    }

    /// Son `recent_window_samples` örneğin ortalama mikro-volatilitesi (bps).
    pub fn recent_volatility_bps(&self) -> Option<f64> {
        if self.recent_samples_bps.is_empty() {
            return None;
        }
        let sum: f64 = self.recent_samples_bps.iter().sum();
        Some(sum / self.recent_samples_bps.len() as f64)
    }

    fn push_sample(&mut self, sigma_bps: f64, is_locked: bool, now_ms: u64) {
        if !sigma_bps.is_finite() || sigma_bps <= 0.0 {
            return;
        }
        let due = self
            .last_sample_ms
            .map_or(true, |ts| now_ms.saturating_sub(ts) >= self.sample_interval_ms);
        if !due {
            return;
        }
        self.last_sample_ms = Some(now_ms);

        if self.recent_samples_bps.len() >= self.recent_window_samples.max(1) {
            self.recent_samples_bps.pop_front();
        }
        self.recent_samples_bps.push_back(sigma_bps);

        if !is_locked {
            if self.volatility_history_bps.len() >= self.history_capacity.max(1) {
                self.volatility_history_bps.pop_front();
            }
            self.volatility_history_bps.push_back(sigma_bps);
            self.cached_median_bps = Self::compute_median(&self.volatility_history_bps);
        }
    }

    /// Volatilite örneğini işler ve kasa kilitliyse açılma koşullarını değerlendirir.
    /// Kilit bu çağrıda açılmalıysa `true` döner (sayaçları da günceller).
    pub fn evaluate(
        &mut self,
        sigma_bps: f64,
        regime: SpotRegimeKind,
        is_locked: bool,
        now_ms: u64,
    ) -> bool {
        self.push_sample(sigma_bps, is_locked, now_ms);

        if !is_locked {
            self.locked_since_ms = None;
            self.calm_since_ms = None;
            self.last_status = RegimeUnlockStatus::NotLocked;
            return false;
        }

        let locked_since = *self.locked_since_ms.get_or_insert(now_ms);

        if self.auto_unlocks_today >= self.max_auto_unlocks_per_day {
            self.calm_since_ms = None;
            self.last_status = RegimeUnlockStatus::DailyUnlockQuotaUsed;
            return false;
        }

        let warmed = self.volatility_history_bps.len() >= self.min_history_samples;
        let median = self.median_volatility_bps().unwrap_or(0.0);
        let recent = self.recent_volatility_bps().unwrap_or(f64::MAX);
        let vol_normal = warmed && median > 0.0 && recent <= median * self.median_tolerance;
        let consolidating = regime == SpotRegimeKind::TwoSidedConsolidation;

        // Sakinlik saati soğuma süresinden bağımsız işler: soğuma bittiğinde piyasa
        // zaten 5 dk'dır dengeliyse kilit hemen açılır.
        if vol_normal && consolidating {
            self.calm_since_ms.get_or_insert(now_ms);
        } else {
            self.calm_since_ms = None;
        }

        let elapsed = now_ms.saturating_sub(locked_since);
        if elapsed < self.min_cooldown_ms {
            self.last_status = RegimeUnlockStatus::CoolingDown {
                remaining_ms: self.min_cooldown_ms - elapsed,
            };
            return false;
        }
        if !warmed {
            self.last_status = RegimeUnlockStatus::WarmingUp {
                samples: self.volatility_history_bps.len(),
                required: self.min_history_samples,
            };
            return false;
        }
        if !vol_normal {
            self.last_status = RegimeUnlockStatus::VolatilityElevated {
                recent_bps: recent,
                median_bps: median,
            };
            return false;
        }
        let calm_ms = self
            .calm_since_ms
            .map_or(0, |since| now_ms.saturating_sub(since));
        if calm_ms < self.required_calm_ms {
            self.last_status = RegimeUnlockStatus::AwaitingConsolidation {
                calm_ms,
                required_ms: self.required_calm_ms,
            };
            return false;
        }

        self.auto_unlocks_today = self.auto_unlocks_today.saturating_add(1);
        self.last_unlock_ms = Some(now_ms);
        self.locked_since_ms = None;
        self.calm_since_ms = None;
        self.last_status = RegimeUnlockStatus::Unlocked;
        true
    }

    /// Yeni işlem günü: otomatik açma hakkını ve kilit sayaçlarını sıfırlar (volatilite geçmişi korunur).
    pub fn on_new_day(&mut self) {
        self.auto_unlocks_today = 0;
        self.locked_since_ms = None;
        self.calm_since_ms = None;
        self.last_status = RegimeUnlockStatus::NotLocked;
    }
}

/// Faz 38.2: Kasanın 60 günlük 2x bileşik yörüngesine göre konumu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompoundingPace {
    /// Kasa yörüngenin üstünde: kazanılanı korumak için risk %25 azaltılır
    AheadOfCurve,
    /// Kasa yörünge bandında (±%1): tam risk
    OnTrack,
    /// Kasa yörüngenin altında: risk ARTIRILMAZ (Martingale yok), tam risk
    BehindCurve,
    /// 2x hedefine ulaşıldı: risk yarıya iner
    TargetReached,
}

impl CompoundingPace {
    pub fn label_tr(&self) -> &'static str {
        match self {
            CompoundingPace::AheadOfCurve => "🚀 YÖRÜNGE ÜSTÜ (Kârı Koru: Risk x0.75)",
            CompoundingPace::OnTrack => "🎯 YÖRÜNGEDE (Tam Bileşik Risk x1.00)",
            CompoundingPace::BehindCurve => "🐢 YÖRÜNGE ALTI (Martingale Yok: Risk x1.00)",
            CompoundingPace::TargetReached => "🏆 2X HEDEFİ TAMAMLANDI (Risk x0.50)",
        }
    }
}

/// Faz 38.2: Güncel net kasaya göre yeniden hesaplanan bileşik boyutlandırma özeti.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CompoundingSizerSnapshot {
    /// Güncel net kasa ($)
    pub current_equity_usd: f64,
    /// 60. gün 2x hedef kasa ($)
    pub target_equity_usd: f64,
    /// Bugünün başında yörüngede olunması gereken kasa ($)
    pub trajectory_equity_usd: f64,
    /// Kasanın yörüngeden sapması (%)
    pub deviation_from_curve_pct: f64,
    /// Bugün dahil kalan gün sayısı
    pub remaining_days: u32,
    /// Güncel kasadan 2x hedefe kalan günlerde ulaşmak için gereken günlük bileşik oran (%)
    pub required_daily_rate_pct: f64,
    /// Yörüngeye göre konum
    pub pace: CompoundingPace,
    /// Konuma göre risk çarpanı (`0.5..=1.0`, asla > 1.0)
    pub pace_risk_multiplier: f64,
}

/// Faz 38.2: Gerçek 2x Bileşik Büyüme Boyutlandırıcısı (`TrueCompoundingSizer`).
///
/// Risk bütçesi sabit dolar değil, her işlemden sonra güncel net kasa (`current_equity_usd`)
/// üzerinden yeniden hesaplanır. Kasanın 2x yörüngesine göre konumu risk çarpanını belirler:
/// önde ise kazanç korunur, geride ise risk asla artırılmaz (kayıp kovalamak yok).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrueCompoundingSizer {
    /// Hedef büyüme katı (`2.0` = 2x)
    pub target_multiple: f64,
    /// Yörünge bandı toleransı (`1.0` = ±%1)
    pub on_track_tolerance_pct: f64,
    /// Yörüngenin üstündeyken risk çarpanı (`0.75`)
    pub ahead_risk_multiplier: f64,
    /// Hedefe ulaşıldığında risk çarpanı (`0.5`)
    pub target_reached_risk_multiplier: f64,
    /// Borsa minimum emir büyüklüğü ($). Altındaki pozisyonlar şişirilmez, reddedilir.
    pub min_order_notional_usd: f64,
}

impl Default for TrueCompoundingSizer {
    fn default() -> Self {
        Self {
            target_multiple: 2.0,
            on_track_tolerance_pct: 1.0,
            ahead_risk_multiplier: 0.75,
            target_reached_risk_multiplier: 0.5,
            min_order_notional_usd: 10.0,
        }
    }
}

impl TrueCompoundingSizer {
    /// Kasa durumundan yörünge konumunu, gereken günlük oranı ve risk çarpanını hesaplar.
    pub fn snapshot(
        &self,
        initial_equity_usd: f64,
        current_equity_usd: f64,
        active_day: u32,
        target_days: u32,
        daily_target_pct: f64,
    ) -> CompoundingSizerSnapshot {
        let initial = initial_equity_usd.max(1e-6);
        let current = current_equity_usd.max(0.0);
        let target_equity_usd = initial * self.target_multiple;
        let elapsed_days = active_day.max(1) - 1;
        let trajectory_equity_usd =
            initial * (1.0 + daily_target_pct / 100.0).powi(elapsed_days as i32);
        let remaining_days = target_days.saturating_sub(elapsed_days).max(1);

        let required_daily_rate_pct = if current >= target_equity_usd || current <= 1e-6 {
            0.0
        } else {
            ((target_equity_usd / current).powf(1.0 / remaining_days as f64) - 1.0) * 100.0
        };

        let deviation_from_curve_pct =
            ((current - trajectory_equity_usd) / trajectory_equity_usd) * 100.0;

        let pace = if current >= target_equity_usd {
            CompoundingPace::TargetReached
        } else if deviation_from_curve_pct > self.on_track_tolerance_pct {
            CompoundingPace::AheadOfCurve
        } else if deviation_from_curve_pct >= -self.on_track_tolerance_pct {
            CompoundingPace::OnTrack
        } else {
            CompoundingPace::BehindCurve
        };

        let pace_risk_multiplier = match pace {
            CompoundingPace::TargetReached => self.target_reached_risk_multiplier,
            CompoundingPace::AheadOfCurve => self.ahead_risk_multiplier,
            CompoundingPace::OnTrack | CompoundingPace::BehindCurve => 1.0,
        }
        .clamp(0.0, 1.0);

        CompoundingSizerSnapshot {
            current_equity_usd: current,
            target_equity_usd,
            trajectory_equity_usd,
            deviation_from_curve_pct,
            remaining_days,
            required_daily_rate_pct,
            pace,
            pace_risk_multiplier,
        }
    }
}

/// Faz 22: 60 Günde 2x Bileşik Kasa, Komisyon Kalkanı ve Anti-Martingale Kelly Motoru (`[k]`).
#[derive(Debug, Clone)]
pub struct KellyCompoundingVault {
    /// Başlangıç sermayesi (`$100.0`, `$300.0`, `$1,000.0`)
    pub initial_equity_usd: f64,
    /// Güncel toplam kasa bakiyesi ($)
    pub current_equity_usd: f64,
    /// Kasanın ulaştığı en yüksek zirve bakiye (`High-Water Mark`, $)
    pub high_water_mark_usd: f64,
    /// Mevcut işlem gününün başlangıç bakiyesi ($)
    pub day_start_equity_usd: f64,
    /// 60 günlük `2x` maratonunda mevcut gün (`1..=60`)
    pub active_day: u32,
    /// Toplam hedef gün sayısı (`60`)
    pub target_days_2x: u32,
    /// Üst üste stop olan işlem sayısı (`>= 2` olduğunda Anti-Martingale yarı-risk `%0.8` devreye girer)
    pub consecutive_losses: u32,
    /// Toplam tamamlanan işlem sayısı
    pub total_trades: u32,
    /// Net kârla kapanan işlem sayısı
    pub winning_trades: u32,
    /// Sert efektif kaldıraç tavanı (`3.0` -> `Max 3x`)
    pub max_effective_leverage: f64,
    /// Maksimum komisyon erozyonu eşiği (`20.0` -> `%20`)
    pub max_fee_erosion_pct: f64,
    /// Faz 34.1: Günlük zarar kesici şalter sınırı (`2.5` -> `-%2.5`)
    pub daily_loss_limit_pct: f64,
    /// Faz 34.1: Üst üste stop kesici şalter sınırı (`3` -> `3 stop`)
    pub max_consecutive_losses: u32,
    /// Günlük `2x` bileşik büyüme hedef yüzdesi (`1.16` -> `+1.16%/gün`)
    pub daily_compound_target_pct: f64,
    /// Faz 38.1: Şalterin ölçtüğü oturum başlangıç bakiyesi. Normalde gün başıyla aynıdır;
    /// otomatik kilit açıldığında güncel kasaya taşınır ($)
    pub session_start_equity_usd: f64,
    /// Faz 38.1: Otomatik kilit açma sonrası deneme modu (yarım risk, yarım zarar limiti, 2 stop)
    pub probation_active: bool,
    /// Faz 38.1: Volatilite Sönümlenmesiyle Akıllı Kilit Açma motoru
    pub regime_unlock: RegimeDecayAutoUnlock,
    /// Faz 38.2: Gerçek 2x Bileşik Büyüme Boyutlandırıcısı
    pub compounding_sizer: TrueCompoundingSizer,
    /// Faz 38.1: TUI'ye bir kez gösterilecek "kilit açıldı" bildirimi
    pending_unlock_notice: bool,
}

impl Default for KellyCompoundingVault {
    fn default() -> Self {
        Self::new(100.0)
    }
}

impl KellyCompoundingVault {
    /// Kasa zirvedeyken (`High-Water Mark`) işlem başı standart Kelly risk yüzdesi (`%1.6`).
    pub const BASE_RISK_PCT: f64 = 1.6;
    /// Üst üste 2 stop yenildiğinde devreye giren Anti-Martingale yarı-risk yüzdesi (`%0.8`).
    pub const THROTTLED_RISK_PCT: f64 = 0.8;

    pub fn new(initial_equity_usd: f64) -> Self {
        let init = initial_equity_usd.max(10.0);
        Self {
            initial_equity_usd: init,
            current_equity_usd: init,
            high_water_mark_usd: init,
            day_start_equity_usd: init,
            active_day: 1,
            target_days_2x: 60,
            consecutive_losses: 0,
            total_trades: 0,
            winning_trades: 0,
            max_effective_leverage: 3.0,
            max_fee_erosion_pct: 20.0,
            daily_loss_limit_pct: 2.5,
            max_consecutive_losses: 3,
            daily_compound_target_pct: 1.16,
            session_start_equity_usd: init,
            probation_active: false,
            regime_unlock: RegimeDecayAutoUnlock::new(),
            compounding_sizer: TrueCompoundingSizer::default(),
            pending_unlock_notice: false,
        }
    }

    /// Başlangıç sermayesi (`$100 -> $300 -> $1,000`) değiştirildiğinde kasayı yeni sermayeye göre ölçekler.
    pub fn set_initial_equity(&mut self, new_initial_usd: f64) {
        let clean = new_initial_usd.max(10.0);
        let ratio = if self.initial_equity_usd > 0.0 {
            self.current_equity_usd / self.initial_equity_usd
        } else {
            1.0
        };
        let day_ratio = if self.initial_equity_usd > 0.0 {
            self.day_start_equity_usd / self.initial_equity_usd
        } else {
            1.0
        };
        let hwm_ratio = if self.initial_equity_usd > 0.0 {
            self.high_water_mark_usd / self.initial_equity_usd
        } else {
            1.0
        };
        let session_ratio = if self.initial_equity_usd > 0.0 {
            self.session_start_equity_usd / self.initial_equity_usd
        } else {
            1.0
        };
        self.initial_equity_usd = clean;
        self.current_equity_usd = clean * ratio;
        self.day_start_equity_usd = clean * day_ratio;
        self.high_water_mark_usd = clean * hwm_ratio;
        self.session_start_equity_usd = clean * session_ratio;
    }

    /// Kasayı başlangıç sermayesine sıfırlar.
    pub fn reset(&mut self) {
        self.current_equity_usd = self.initial_equity_usd;
        self.high_water_mark_usd = self.initial_equity_usd;
        self.day_start_equity_usd = self.initial_equity_usd;
        self.session_start_equity_usd = self.initial_equity_usd;
        self.active_day = 1;
        self.consecutive_losses = 0;
        self.total_trades = 0;
        self.winning_trades = 0;
        self.probation_active = false;
        self.pending_unlock_notice = false;
        self.regime_unlock.on_new_day();
    }

    /// Yeni işlem gününü başlatır: gün/oturum bakiyesini güncel kasaya taşır, o güne ait
    /// şalter sayaçlarını (ardışık stop, deneme modu, otomatik açma hakkı) sıfırlar.
    pub fn start_new_day(&mut self, day: u32) {
        self.active_day = day.max(1);
        self.day_start_equity_usd = self.current_equity_usd;
        self.session_start_equity_usd = self.current_equity_usd;
        self.consecutive_losses = 0;
        self.probation_active = false;
        self.pending_unlock_notice = false;
        self.regime_unlock.on_new_day();
    }

    /// Faz 38.1: Şalterin oturum zarar limiti (deneme modunda yarıya iner).
    pub fn effective_loss_limit_pct(&self) -> f64 {
        if self.probation_active {
            self.daily_loss_limit_pct * 0.5
        } else {
            self.daily_loss_limit_pct
        }
    }

    /// Faz 38.1: Şalterin ardışık stop limiti (deneme modunda 1 eksik, en az 1).
    pub fn effective_max_consecutive_losses(&self) -> u32 {
        if self.probation_active {
            self.max_consecutive_losses.saturating_sub(1).max(1)
        } else {
            self.max_consecutive_losses
        }
    }

    /// Faz 38.1: Şalterin ölçtüğü oturum kâr/zarar yüzdesi (otomatik açmadan sonra yeni baz).
    pub fn session_pnl_pct(&self) -> f64 {
        if self.session_start_equity_usd <= 1e-6 {
            return 0.0;
        }
        ((self.current_equity_usd - self.session_start_equity_usd) / self.session_start_equity_usd)
            * 100.0
    }

    /// Faz 38.1: Volatilite örneğini ve rejimi işler; koşullar sağlanırsa şalter kilidini
    /// otomatik açıp deneme moduna geçer. Kilit bu çağrıda açıldıysa `true` döner.
    pub fn on_regime_tick(&mut self, sigma_bps: f64, regime: SpotRegimeKind, now_ms: u64) -> bool {
        let locked = self.is_circuit_breaker_triggered();
        if !self.regime_unlock.evaluate(sigma_bps, regime, locked, now_ms) {
            return false;
        }
        // Yeni oturum bazı: zarar limiti güncel kasadan ölçülür, stop serisi sıfırlanır.
        // HWM çekilme küçültmesi (Faz 34.2) korunur; deneme modu riski ayrıca yarıya indirir.
        self.session_start_equity_usd = self.current_equity_usd;
        self.consecutive_losses = 0;
        self.probation_active = true;
        self.pending_unlock_notice = true;
        true
    }

    /// Faz 38.1: Bekleyen "kilit açıldı" bildirimini bir kez döndürür.
    pub fn take_unlock_notice(&mut self) -> bool {
        std::mem::take(&mut self.pending_unlock_notice)
    }

    /// Faz 38.2: Güncel kasaya göre 2x yörünge konumu ve gereken günlük oran.
    pub fn compounding_snapshot(&self) -> CompoundingSizerSnapshot {
        self.compounding_sizer.snapshot(
            self.initial_equity_usd,
            self.current_equity_usd,
            self.active_day,
            self.target_days_2x,
            self.daily_compound_target_pct,
        )
    }

    /// Faz 38: İşleme uygulanacak nihai risk yüzdesi:
    /// HWM/Anti-Martingale riski (Faz 34.2) × yörünge çarpanı (Faz 38.2) × deneme modu (Faz 38.1).
    pub fn effective_risk_pct(&self) -> f64 {
        let pace_mult = self.compounding_snapshot().pace_risk_multiplier;
        let probation_mult = if self.probation_active { 0.5 } else { 1.0 };
        (self.active_risk_pct() * pace_mult * probation_mult).clamp(0.2, Self::BASE_RISK_PCT)
    }

    /// Üst üste 2 veya daha fazla stop yenildiği için Anti-Martingale yarı-risk (`%0.8`) modunun aktif olup olmadığını döndürür.
    pub fn is_drawdown_throttled(&self) -> bool {
        self.consecutive_losses >= 2
    }

    /// Faz 34.2: Kasa zirvesinden (High-Water Mark) olan çekilme yüzdesini (`%`) döndürür.
    pub fn drawdown_from_hwm_pct(&self) -> f64 {
        if self.high_water_mark_usd <= 1e-6 {
            return 0.0;
        }
        let diff = self.high_water_mark_usd - self.current_equity_usd;
        if diff <= 0.0 {
            0.0
        } else {
            (diff / self.high_water_mark_usd) * 100.0
        }
    }

    /// Faz 34.2: Kasa zirvesinden geriye her %1 çekilmede risk bütçesini %50 azaltan çarpanı döndürür.
    /// - Çekilme < %1.0: 1.0x (Tam Risk)
    /// - Çekilme >= %1.0: 0.5x (%50 Küçültme)
    /// - Çekilme >= %2.0: 0.25x (%75 Küçültme)
    pub fn streak_scaling_multiplier(&self) -> f64 {
        let dd_pct = self.drawdown_from_hwm_pct();
        let steps = (dd_pct / 1.0).floor() as i32;
        0.5_f64.powi(steps.max(0))
    }

    /// Faz 34.2: Dinamik Kelly Pozisyon Küçültme (Streak Scaling) ve Anti-Martingale ile aktif risk yüzdesi.
    /// - Zirveden geriye her %1 çekilmede risk otomatik olarak %50 oranında azaltılır (%1.6 -> %0.8 -> %0.4),
    /// - Üst üste 2 stop yenildiğinde risk en fazla %0.8 ile sınırlandırılır.
    pub fn active_risk_pct(&self) -> f64 {
        let base = Self::BASE_RISK_PCT;
        let streak_mult = self.streak_scaling_multiplier();
        let mut risk = base * streak_mult;

        if self.consecutive_losses >= 2 && risk > Self::THROTTLED_RISK_PCT {
            risk = Self::THROTTLED_RISK_PCT;
        }

        risk.clamp(0.2, Self::BASE_RISK_PCT)
    }

    /// Günlük net kâr/zarar tutarını ($) döndürür.
    pub fn daily_pnl_usd(&self) -> f64 {
        self.current_equity_usd - self.day_start_equity_usd
    }

    /// Günlük net kâr/zarar yüzdesini (`%`) döndürür.
    pub fn daily_pnl_pct(&self) -> f64 {
        if self.day_start_equity_usd <= 1e-6 {
            return 0.0;
        }
        ((self.current_equity_usd - self.day_start_equity_usd) / self.day_start_equity_usd) * 100.0
    }

    /// Başlangıç sermayesine göre toplam bileşik büyüme yüzdesini (`%`) döndürür.
    pub fn total_growth_pct(&self) -> f64 {
        if self.initial_equity_usd <= 1e-6 {
            return 0.0;
        }
        ((self.current_equity_usd - self.initial_equity_usd) / self.initial_equity_usd) * 100.0
    }

    /// `2x` (`+100%`) hedefine olan ilerleme yüzdesini (`0.0..=100.0`) döndürür.
    pub fn progress_toward_2x_pct(&self) -> f64 {
        self.total_growth_pct().clamp(0.0, 100.0)
    }

    /// 60 günlük `+1.16%/gün` bileşik yörüngede belirli bir günün (`1..=60`) sonunda olması gereken hedef bakiyeyi döndürür.
    pub fn target_equity_for_day(&self, day: u32) -> f64 {
        let rate = self.daily_compound_target_pct / 100.0;
        self.initial_equity_usd * (1.0 + rate).powi(day as i32)
    }

    /// Faz 34.1: Günlük net zarar `-%2.5` sınırına veya üst üste 3 stopa ulaşıp ulaşmadığını döndürür.
    /// Faz 38.1: Otomatik açma sonrası deneme modunda limitler yarı zarar / 2 stopa iner
    /// ve zarar, açılış anındaki kasadan (oturum bazı) ölçülür.
    pub fn is_circuit_breaker_triggered(&self) -> bool {
        self.session_pnl_pct() <= -self.effective_loss_limit_pct()
            || self.consecutive_losses >= self.effective_max_consecutive_losses()
    }

    /// Faz 34.1: Şalterin atma nedenini döndürür.
    pub fn circuit_breaker_reason_tr(&self) -> Option<&'static str> {
        let pnl_breached = self.session_pnl_pct() <= -self.effective_loss_limit_pct();
        let streak_breached = self.consecutive_losses >= self.effective_max_consecutive_losses();

        if self.probation_active && (pnl_breached || streak_breached) {
            Some("Deneme Modu Şalteri (Otomatik Açma Sonrası Yarı Limit Aşıldı)")
        } else if pnl_breached && streak_breached {
            Some("Günlük Sert Zarar (-%2.5) ve Üst Üste 3 Stop Aşıldı")
        } else if pnl_breached {
            Some("Günlük Sert Zarar Şalteri (-%2.5 Net Zarar)")
        } else if streak_breached {
            Some("Revenge Trading Kalkanı (Üst Üste 3 Stop)")
        } else {
            None
        }
    }

    /// Güncel günlük şalter / bileşik hedef durumunu döndürür.
    pub fn daily_state(&self) -> VaultDailyState {
        let pct = self.daily_pnl_pct();
        if self.is_circuit_breaker_triggered() {
            VaultDailyState::CircuitBreakerLocked
        } else if pct >= self.daily_compound_target_pct {
            VaultDailyState::CompoundTargetReached
        } else {
            VaultDailyState::ActiveTrading
        }
    }

    /// Tamamlanan bir işlemin net kâr/zarar sonucunu ($) kasaya işler:
    /// - Üst üste 2 kayıpta (`consecutive_losses >= 2`) Anti-Martingale riski yarıya (`%0.8`) indirir,
    /// - Net kârlı işlemde (`net_pnl_usd > 0.0`) kayıp serisini sıfırlayarak riski normale (`%1.6`) döndürür.
    pub fn record_trade_outcome(&mut self, net_pnl_usd: f64) {
        if !net_pnl_usd.is_finite() {
            return;
        }
        self.current_equity_usd = (self.current_equity_usd + net_pnl_usd).max(1.0);
        self.total_trades = self.total_trades.saturating_add(1);

        if net_pnl_usd > 0.0 {
            self.winning_trades = self.winning_trades.saturating_add(1);
            self.consecutive_losses = 0;
            if self.current_equity_usd > self.high_water_mark_usd {
                self.high_water_mark_usd = self.current_equity_usd;
            }
        } else if net_pnl_usd < 0.0 {
            self.consecutive_losses = self.consecutive_losses.saturating_add(1);
        }
    }

    /// Verilen Stop-Loss mesafesi (`bps`), beklenen `net_rr` ve giriş fiyatı için:
    /// 1. Anti-Martingale dinamik risk bütçesini (`%1.6` veya `%0.8`),
    /// 2. Sert Kaldıraç Tavanını (`Max 3x Efektif Kaldıraç`),
    /// 3. `%20` Komisyon Erozyonu Filtresini (`Taker` vs `📌 MAKER POST-ONLY`),
    /// 4. Günlük Zarar Kesici Şalter (`-%3.0`) kilidini hesaplar.
    pub fn evaluate_position_sizing(
        &self,
        stop_distance_bps: f64,
        net_rr: f64,
        entry_price: f64,
        is_long: bool,
        spread_bps: f64,
    ) -> KellySizingAllocation {
        let daily_state = self.daily_state();
        // Faz 38.2: Risk bütçesi her çağrıda güncel net kasadan ve 2x yörünge konumundan yeniden hesaplanır.
        let pace_snapshot = self.compounding_snapshot();
        let risk_pct = self.effective_risk_pct();
        let risk_budget_usd = self.current_equity_usd * (risk_pct / 100.0);
        let safe_stop_bps = stop_distance_bps.max(5.0);
        let stop_fraction = safe_stop_bps / 10_000.0;

        let raw_unclamped_position_usd = risk_budget_usd / stop_fraction;
        let max_allowed_position_usd = self.current_equity_usd * self.max_effective_leverage;

        let (position_size_usd, leverage_clamped) =
            if daily_state == VaultDailyState::CircuitBreakerLocked {
                (0.0, false)
            } else if raw_unclamped_position_usd > max_allowed_position_usd {
                (max_allowed_position_usd, true)
            } else {
                (raw_unclamped_position_usd, false)
            };

        let effective_leverage = if self.current_equity_usd > 1e-6 {
            position_size_usd / self.current_equity_usd
        } else {
            0.0
        };

        // Gidiş-dönüş (Giriş + Çıkış) Taker komisyonu (~10 bps) + kayma (~2 bps) = ~12 bps
        let roundtrip_taker_bps = (10.0 + spread_bps.clamp(1.0, 10.0)).clamp(11.0, 22.0);
        let roundtrip_taker_fee_usd = position_size_usd * (roundtrip_taker_bps / 10_000.0);

        let expected_reward_bps = safe_stop_bps * net_rr.max(0.5);
        let expected_gross_profit_usd = position_size_usd * (expected_reward_bps / 10_000.0);

        let fee_erosion_pct = if expected_gross_profit_usd > 1e-6 {
            (roundtrip_taker_fee_usd / expected_gross_profit_usd) * 100.0
        } else {
            100.0
        };

        let execution_mode = if fee_erosion_pct > self.max_fee_erosion_pct {
            // Taker komisyon + kayma, beklenen brüt kârın %20'sinden fazlasını eritiyor!
            // Taker giriş reddedilir ve pasif Maker (Post-Only) limit fiyatı önerilir.
            let half_spread_offset = (spread_bps.max(1.0) * 0.5) / 10_000.0;
            let limit_price = if is_long {
                entry_price * (1.0 - half_spread_offset)
            } else {
                entry_price * (1.0 + half_spread_offset)
            };
            OrderExecutionMode::MakerPostOnly { limit_price }
        } else {
            OrderExecutionMode::TakerAllowed
        };

        KellySizingAllocation {
            risk_pct,
            risk_budget_usd,
            raw_unclamped_position_usd,
            position_size_usd,
            effective_leverage,
            leverage_clamped,
            roundtrip_taker_fee_usd,
            expected_gross_profit_usd,
            fee_erosion_pct,
            execution_mode,
            daily_state,
            compounding_pace: pace_snapshot.pace,
            pace_risk_multiplier: pace_snapshot.pace_risk_multiplier,
            below_min_notional: daily_state != VaultDailyState::CircuitBreakerLocked
                && position_size_usd < self.compounding_sizer.min_order_notional_usd,
        }
    }
}

/// Faz 23: 3-Aşamalı Seans Likidite Avı (`Sweep -> Emilim -> Mikro-BOS`) ve `🧲 VWAP MIKNATIS DÖNÜŞÜ` Durum Makinesi.
///
/// Düşen bıçağı tutma (erken giriş) hatasını sıfırlamak için:
/// 1. `Stage1LiquiditySweep`: Seans tepe/dip seviyesi delindi (Asla erken giriş sinyali üretmez!),
/// 2. `Stage2InstitutionalAbsorption`: Kırılım noktasında `🧊 Iceberg` veya `CVD` uyumsuzluğu ile emilim doğrulandı,
/// 3. `Stage3MicroBosReclaim`: Fiyat süpürülen seviyenin içine geri dönüp (`Reclaim`) ilk karşıt kademeyi hacimli kırdı (`Micro-BOS`)!
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SweepReclaimStage {
    /// Aktif bir seans tepe/dip likidite süpürmesi yok.
    Idle,
    /// 1. Aşama: Seans dibi (`Side::Bid`) veya tepesi (`Side::Ask`) delindi; düşen bıçak tehlikesi var, emilim bekleniyor!
    Stage1LiquiditySweep {
        direction: Side,
        swept_level: f64,
        extreme_price: f64,
        swept_at_ms: u64,
        outside_2sigma: bool,
    },
    /// 2. Aşama: Kırılım noktasında kurumsal emilim (`🧊 Iceberg` veya `CVD` uyumsuzluğu) doğrulandı; `Micro-BOS` bekleniyor!
    Stage2InstitutionalAbsorption {
        direction: Side,
        swept_level: f64,
        extreme_price: f64,
        absorbed_at_ms: u64,
        outside_2sigma: bool,
    },
    /// 3. Aşama: Fiyat süpürülen seviyenin içine geri dönüp karşıt kademeyi hacimli kırdı (`Micro-BOS / Reclaim`) -> GİRİŞ ONAYLANDI!
    Stage3MicroBosReclaim {
        direction: Side,
        swept_level: f64,
        extreme_price: f64,
        reclaim_price: f64,
        confirmed_at_ms: u64,
        /// Isınmış (`is_warmed_up`) Rolling VWAP'ın ±2σ bandı dışından döndüyse `🧲 VWAP MIKNATIS DÖNÜŞÜ` olarak işaretlenir.
        is_vwap_magnet: bool,
        vwap_target: Option<f64>,
    },
}

impl Default for SweepReclaimStage {
    fn default() -> Self {
        Self::Idle
    }
}

impl SweepReclaimStage {
    /// 3 aşamanın tamamlanıp güvenli giriş onayının (`Micro-BOS`) verilip verilmediğini döndürür.
    pub fn is_entry_confirmed(&self) -> bool {
        matches!(self, SweepReclaimStage::Stage3MicroBosReclaim { .. })
    }

    /// TUI üzerinde gösterilecek 3-aşamalı durum rozetini üretir.
    pub fn badge(&self) -> Option<String> {
        match *self {
            SweepReclaimStage::Idle => None,
            SweepReclaimStage::Stage1LiquiditySweep {
                direction,
                swept_level,
                ..
            } => {
                let pool = if direction == Side::Bid {
                    "Seans Dibi"
                } else {
                    "Seans Tepesi"
                };
                Some(format!(
                    "[ LİKİDİTE AVI (1/3): ⚠️ {pool} (${swept_level:.2}) Süpürüldü — Emilim Bekleniyor (GİRME!) ]"
                ))
            }
            SweepReclaimStage::Stage2InstitutionalAbsorption {
                direction,
                swept_level,
                ..
            } => {
                let dir_str = if direction == Side::Bid {
                    "Dipte Alıcı Emilimi"
                } else {
                    "Tepede Satıcı Emilimi"
                };
                Some(format!(
                    "[ LİKİDİTE AVI (2/3): 🧊 {dir_str} (${swept_level:.2}) — Micro-BOS Bekleniyor ]"
                ))
            }
            SweepReclaimStage::Stage3MicroBosReclaim {
                direction,
                swept_level,
                reclaim_price,
                is_vwap_magnet,
                vwap_target,
                ..
            } => {
                let dir_str = if direction == Side::Bid {
                    "LONG"
                } else {
                    "SHORT"
                };
                if is_vwap_magnet {
                    let vwap_str = vwap_target
                        .map(|v| format!(" ──► VWAP Hedef: ${v:.2}"))
                        .unwrap_or_default();
                    Some(format!(
                        "[ 🧲 VWAP MIKNATIS DÖNÜŞÜ (3/3 ONAYLI {dir_str}): ${swept_level:.2} Geri Kazanıldı (${reclaim_price:.2}){vwap_str} ]"
                    ))
                } else {
                    Some(format!(
                        "[ 🎯 SEANS SWEEP & MICRO-BOS ONAYLI (3/3 {dir_str}): ${swept_level:.2} Geri Kazanıldı (${reclaim_price:.2}) ]"
                    ))
                }
            }
        }
    }
}

/// Emir yönü (Alış veya Satış kademesi).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Side {
    Bid,
    Ask,
}

impl Side {
    pub fn as_str(&self) -> &'static str {
        match self {
            Side::Bid => "BID",
            Side::Ask => "ASK",
        }
    }
}

impl From<BookSide> for Side {
    fn from(side: BookSide) -> Self {
        match side {
            BookSide::Bid => Side::Bid,
            BookSide::Ask => Side::Ask,
        }
    }
}

/// Tespit edilen piyasa anomalisi türü.
#[derive(Debug, Clone, PartialEq)]
pub enum AnomalyKind {
    /// 👻 Balina Spoofing (Sahte Duvar Çekilmesi)
    Spoof {
        side: Side,
        price: f64,
        pulled_qty: f64,
        notional_usd: f64,
        duration_ms: u64,
        fill_rate_pct: f64,
    },
    /// 🧊 Buzdağı (Iceberg) Gizli Emir
    Iceberg {
        side: Side,
        price: f64,
        visible_qty: f64,
        executed_qty: f64,
    },
    /// ⚖️ Ani Emir Defteri Dengesizliği (OBI) Kayması
    ObiShift {
        previous_obi: f64,
        current_obi: f64,
    },
    /// 💥 Agresif Balina Piyasa Baskını (Market Sweep)
    MarketSweep {
        side: Side,
        price_start: f64,
        price_end: f64,
        total_qty: f64,
        total_usd: f64,
        duration_ms: u64,
        level_count: usize,
    },
}

impl AnomalyKind {
    /// TUI IDS radarı için birinci satır başlık metnini üretir.
    pub fn headline(&self) -> String {
        match self {
            AnomalyKind::Spoof { side, .. } => {
                format!("👻 SPOOF TESPİT EDİLDİ ({})", side.as_str())
            }
            AnomalyKind::Iceberg { side, .. } => {
                format!("🧊 ICEBERG TESPİT EDİLDİ ({})", side.as_str())
            }
            AnomalyKind::ObiShift { .. } => "⚖️ ANİ OBI KAYMASI TESPİT EDİLDİ".to_string(),
            AnomalyKind::MarketSweep { side, .. } => {
                let dir = match side {
                    Side::Bid => "ALIM",
                    Side::Ask => "SATIŞ",
                };
                format!("💥 AGRESİF {} BASKINI (SWEEP)", dir)
            }
        }
    }

    /// TUI IDS radarı için ağaç yapısındaki (`└─ ...`) birinci detay satırını üretir.
    pub fn detail_primary(&self) -> String {
        self.detail_primary_with_asset("BTC")
    }

    /// TUI IDS radarı için aktif baz varlık simgesini (örn. `"ETH"`, `"SOL"`, `"PEPE"`)
    /// kullanarak ağaç yapısındaki birinci detay satırını üretir.
    pub fn detail_primary_with_asset(&self, base_asset: &str) -> String {
        match self {
            AnomalyKind::Spoof {
                pulled_qty,
                notional_usd,
                duration_ms,
                ..
            } => {
                let qty_str = if *pulled_qty >= 1_000_000.0 {
                    format!("{:.2}M", pulled_qty / 1_000_000.0)
                } else if *pulled_qty >= 1_000.0 {
                    format!("{:.1}k", pulled_qty / 1_000.0)
                } else {
                    format!("{:.1}", pulled_qty)
                };
                format!(
                    "└─ {} {} ({}) {}ms'de çekildi",
                    qty_str,
                    base_asset,
                    format_usd_compact(*notional_usd),
                    duration_ms
                )
            }
            AnomalyKind::Iceberg {
                visible_qty,
                executed_qty,
                ..
            } => {
                let vis_str = if *visible_qty >= 1_000_000.0 {
                    format!("{:.2}M", visible_qty / 1_000_000.0)
                } else if *visible_qty >= 1_000.0 {
                    format!("{:.1}k", visible_qty / 1_000.0)
                } else {
                    format!("{:.1}", visible_qty)
                };
                let exec_str = if *executed_qty >= 1_000_000.0 {
                    format!("{:.2}M", executed_qty / 1_000_000.0)
                } else if *executed_qty >= 1_000.0 {
                    format!("{:.1}k", executed_qty / 1_000.0)
                } else {
                    format!("{:.1}", executed_qty)
                };
                format!(
                    "└─ Görünür: {} {} | Gerçekleşen: {} {}",
                    vis_str, base_asset, exec_str, base_asset
                )
            }
            AnomalyKind::ObiShift {
                previous_obi,
                current_obi,
            } => {
                format!(
                    "└─ OBI {:+.2} seviyesinden {:+.2} seviyesine kaydı",
                    previous_obi, current_obi
                )
            }
            AnomalyKind::MarketSweep {
                total_qty,
                total_usd,
                duration_ms,
                level_count,
                ..
            } => {
                let qty_str = if *total_qty >= 1_000_000.0 {
                    format!("{:.2}M", total_qty / 1_000_000.0)
                } else if *total_qty >= 1_000.0 {
                    format!("{:.1}k", total_qty / 1_000.0)
                } else {
                    format!("{:.2}", total_qty)
                };
                format!(
                    "└─ {} {} ({}) {} kademe {}ms'de süpürüldü",
                    qty_str,
                    base_asset,
                    format_usd_compact(*total_usd),
                    level_count,
                    duration_ms
                )
            }
        }
    }

    /// TUI IDS radarı için ikinci detay/yorum satırını üretir.
    pub fn detail_secondary(&self) -> String {
        match self {
            AnomalyKind::Spoof {
                side,
                fill_rate_pct,
                ..
            } => {
                let trap_label = match side {
                    Side::Ask => "Yükseliş Tuzağı!",
                    Side::Bid => "Düşüş Tuzağı!",
                };
                format!("Doluluk: {:.1}% -> {}", fill_rate_pct, trap_label)
            }
            AnomalyKind::Iceberg { side, .. } => match side {
                Side::Bid => "Gizli alıcı satış baskısını emiyor.".to_string(),
                Side::Ask => "Gizli satıcı alış baskısını emiyor.".to_string(),
            },
            AnomalyKind::ObiShift { current_obi, .. } => {
                if *current_obi >= 0.0 {
                    "Alıcı baskısı aniden kontrolü ele aldı.".to_string()
                } else {
                    "Satıcı baskısı aniden kontrolü ele aldı.".to_string()
                }
            }
            AnomalyKind::MarketSweep { side, price_start, price_end, .. } => {
                match side {
                    Side::Bid => format!("Agresif piyasa alıcısı tahtayı ${:.2} -> ${:.2} aralığında deldi!", price_start, price_end),
                    Side::Ask => format!("Agresif piyasa satıcısı tahtayı ${:.2} -> ${:.2} aralığında deldi!", price_start, price_end),
                }
            }
        }
    }
}

/// Dolar tutarını `$9.7M` veya `$500k` biçiminde kısaltarak biçimlendirir.
pub fn format_usd_compact(usd: f64) -> String {
    let abs = usd.abs();
    if abs >= 1_000_000.0 {
        format!("${:.1}M", usd / 1_000_000.0)
    } else if abs >= 1_000.0 {
        format!("${:.0}k", usd / 1_000.0)
    } else {
        format!("${:.0}", usd)
    }
}


/// Algoritmik balina ve bot işlem imzası türü (Faz 16).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WhaleSignatureKind {
    /// 🤖 HFT Market Maker Botu (Düşük varyans, fiyata yapışık çift taraflı yüksek iptal hızı).
    HftMarketMaker,
    /// 🐋 Kurumsal TWAP/VWAP Algoritması (Düşük boyut varyanslı, periyodik kademe tazeleyen Iceberg birikimi).
    InstitutionalTwap,
    /// 🎣 Katmanlı Avcı (Layering Spoof) (Birden fazla kademeye eş zamanlı sahte yığınak yapıp karşı tarafı süpüren avcı).
    LayeringSpoof,
    /// ⚡ Fırsatçı Spekülatif Bot (Büyük hacimli ani spekülatif likidite manipülasyonu).
    OpportunisticWhale,
}

impl WhaleSignatureKind {
    /// Algoritma imzasının terminal etiketini döndürür.
    pub fn as_str(&self) -> &'static str {
        match self {
            WhaleSignatureKind::HftMarketMaker => "🤖 HFT Market Maker",
            WhaleSignatureKind::InstitutionalTwap => "🐋 Kurumsal TWAP/VWAP",
            WhaleSignatureKind::LayeringSpoof => "🎣 Katmanlı Avcı (Layering)",
            WhaleSignatureKind::OpportunisticWhale => "⚡ Fırsatçı Spekülatif Bot",
        }
    }
}

/// Ağ gecikmesi dalgalanmalarından (TCP Jitter) arındırılmış çok değişkenli balina algoritma parmak izi.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WhaleFingerprint {
    pub signature: WhaleSignatureKind,
    /// Algoritma sınıflandırma güven skoru (`%50` - `%99`).
    pub confidence_pct: u8,
    /// İptal / Gerçekleşme Oranı: V_iptal / (V_islem + 1.0)
    pub cancel_to_fill_ratio: f64,
    /// En iyi fiyata olan baz puan uzaklığı (Spread Offset in bps)
    pub spread_offset_bps: f64,
    /// Normalize edilmiş emir boyutu varyansı (σ² normalize)
    pub size_variance_norm: f64,
}

impl WhaleFingerprint {
    /// TUI başlık rozetini üretir: `[İmza: 🤖 HFT Market Maker | Güven: %92]`
    pub fn badge(&self) -> String {
        format!("[İmza: {} | Güven: %{}]", self.signature.as_str(), self.confidence_pct)
    }

    /// Dar terminaller için optimize edilmiş kompakt rozet: `[🤖 HFT Bot %92]`
    pub fn compact_badge(&self) -> String {
        let short_name = match self.signature {
            WhaleSignatureKind::HftMarketMaker => "🤖 HFT Bot",
            WhaleSignatureKind::InstitutionalTwap => "🐋 TWAP",
            WhaleSignatureKind::LayeringSpoof => "🎣 Layering",
            WhaleSignatureKind::OpportunisticWhale => "⚡ Balina",
        };
        format!("[{} %{}]", short_name, self.confidence_pct)
    }
}

/// IDS Radarı üzerinde gösterilecek tek bir anomali kaydı.
#[derive(Debug, Clone, PartialEq)]
pub struct AnomalyRecord {
    pub fingerprint: Option<WhaleFingerprint>,
    pub timestamp: String,
    pub kind: AnomalyKind,
}

/// Spoofing tespiti için izlenen büyük limit emir duvarı.
#[derive(Debug, Clone)]
pub struct TrackedWall {
    pub side: Side,
    pub price: f64,
    pub peak_qty: f64,
    pub current_qty: f64,
    pub executed_qty: f64,
    pub created_at_ms: u64,
    pub last_updated_ms: u64,
}

/// Iceberg tespiti için belirli bir fiyat kademesinde izlenen görünür vs gerçekleşen hacim durumu.
#[derive(Debug, Clone)]
pub struct IcebergState {
    pub side: Side,
    pub price: f64,
    pub visible_qty: f64,
    pub executed_qty: f64,
    pub window_start_ms: u64,
    pub last_updated_ms: u64,
}

/// Agresif kademe süpürme (Market Sweep) tespiti için kısa pencereli işlem kümesi.
#[derive(Debug, Clone)]
struct SweepCluster {
    side: Side,
    start_ms: u64,
    last_ms: u64,
    price_start: f64,
    price_end: f64,
    prices_seen: Vec<OrderedPrice>,
    total_qty: f64,
    total_usd: f64,
}

/// Manipülasyon ve Anomali Tespit Motoru (IDS).
#[derive(Debug)]
pub struct AnomalyDetector {
    pub logs: VecDeque<AnomalyRecord>,
    pub max_logs: usize,
    pub max_spoof_duration_ms: u64,
    pub max_spoof_fill_rate_pct: f64,
    pub iceberg_multiplier: f64,
    pub obi_shift_delta: f64,
    tracked_walls: BTreeMap<(Side, OrderedPrice), TrackedWall>,
    iceberg_states: BTreeMap<(Side, OrderedPrice), IcebergState>,
    last_obi_anchor: Option<(f64, u64)>,
    last_obi_alert_ms: Option<u64>,
    active_sweep: Option<SweepCluster>,
    last_sweep_alert_ms: Option<u64>,
    /// Faz 18: İlk 10 kademe toplam USD derinliğinin tarihsel penceresi (Flash Thinning medyanı için)
    depth_history_usd: VecDeque<f64>,
    last_spoof_event: Option<(Side, u64)>,
    last_iceberg_event: Option<(Side, u64)>,
    last_sweep_event: Option<(Side, u64)>,
    /// Faz 18: Güncel Spot Piyasa Mikro Yapı Rejimi
    pub current_regime: SpotRegimeState,
    /// Faz 20: Gerçekçi Komisyon ve Kayma Cezalı Gölge PnL ve Alfa Motoru (`[t]`)
    pub shadow_alpha: ShadowAlphaEngine,
    /// Faz 21: Aktif 5-Faktörlü Konfluens & Anti-Stop-Hunt `A+` Sniper İşlem Planı
    pub active_sniper_plan: Option<SniperTradePlan>,
    /// Faz 22: 60 Günde 2x Bileşik Kasa, Komisyon Kalkanı ve Anti-Martingale Kelly Motoru (`[k]`)
    pub kelly_vault: KellyCompoundingVault,
    /// Faz 23: 3-Aşamalı Seans Likidite Avı (`Sweep -> Emilim -> Mikro-BOS`) ve `🧲 VWAP Mıknatıs Dönüşü` durumu
    pub sweep_reclaim: SweepReclaimStage,
    /// Faz 37.2: Vadeli fonlama oranı ve tutma süresine yayılmış fonlama maliyeti motoru
    pub funding_drag: FundingDragDeduction,
}

impl Default for AnomalyDetector {
    fn default() -> Self {
        Self::new(200)
    }
}

impl AnomalyDetector {
    pub fn new(max_logs: usize) -> Self {
        let cap = max_logs.max(1);
        Self {
            logs: VecDeque::with_capacity(cap),
            max_logs: cap,
            max_spoof_duration_ms: DEFAULT_MAX_SPOOF_DURATION_MS,
            max_spoof_fill_rate_pct: DEFAULT_MAX_SPOOF_FILL_RATE_PCT,
            iceberg_multiplier: DEFAULT_ICEBERG_MULTIPLIER,
            obi_shift_delta: DEFAULT_OBI_SHIFT_DELTA,
            tracked_walls: BTreeMap::new(),
            iceberg_states: BTreeMap::new(),
            last_obi_anchor: None,
            last_obi_alert_ms: None,
            active_sweep: None,
            last_sweep_alert_ms: None,
            depth_history_usd: VecDeque::with_capacity(DEPTH_HISTORY_CAPACITY),
            last_spoof_event: None,
            last_iceberg_event: None,
            last_sweep_event: None,
            current_regime: SpotRegimeState::default(),
            shadow_alpha: ShadowAlphaEngine::new(),
            active_sniper_plan: None,
            kelly_vault: KellyCompoundingVault::default(),
            sweep_reclaim: SweepReclaimStage::Idle,
            funding_drag: FundingDragDeduction::default(),
        }
    }


    /// İptal edilen balina duvarının ağ gecikmesi jitter'ından arındırılmış
    /// çok değişkenli istatistiksel balina parmak izini hesaplar.
    pub fn fingerprint_spoof(
        &self,
        side: Side,
        price: f64,
        pulled_qty: f64,
        executed_qty: f64,
        duration_ms: u64,
        best_price: Option<f64>,
    ) -> WhaleFingerprint {
        // 1. İptal / Gerçekleşme Oranı: V_iptal / (V_işlem + 1.0)
        let cancel_to_fill_ratio = (pulled_qty / (executed_qty + 1.0)).min(9999.0);

        // 2. Fiyata Göre Konum (Spread Offset in bps): (|P - P_best| / P_best) * 10,000
        let spread_offset_bps = if let Some(best) = best_price {
            if best > 0.0 {
                ((price - best).abs() / best * 10_000.0).max(0.0)
            } else {
                5.0
            }
        } else {
            5.0
        };

        // 3. Eş zamanlı aynı taraftaki diğer izlenen balina duvarları (Katmanlama / Layering analizi)
        let concurrent_same_side = self
            .tracked_walls
            .keys()
            .filter(|(w_side, _)| *w_side == side)
            .count();

        // 4. Boyut varyansı (izlenen duvarların miktarlarından normalize varyans)
        let mut quantities: Vec<f64> = self
            .tracked_walls
            .values()
            .filter(|w| w.side == side)
            .map(|w| w.peak_qty)
            .collect();
        quantities.push(pulled_qty);

        let size_variance_norm = if quantities.len() >= 2 {
            let mean = quantities.iter().sum::<f64>() / (quantities.len() as f64);
            if mean > 0.0 {
                let var = quantities
                    .iter()
                    .map(|q| (q - mean).powi(2))
                    .sum::<f64>()
                    / (quantities.len() as f64);
                (var.sqrt() / mean).min(5.0)
            } else {
                0.05
            }
        } else {
            0.05
        };

        // 5. De-Jittered Algoritmik Kümeleme Kararı
        // Çekilen duvar remove edildiği için concurrent_same_side >= 1 ise
        // aynı anda tahtada en az 1 başka duvar daha vardır (Toplam 2+ kademede Katmanlı Avcı)
        if concurrent_same_side >= 1 {
            // Katmanlı Avcı (Layering Spoof): Birden fazla kademede eş zamanlı duvar veya kademeli yığınak
            let confidence = (88 + (concurrent_same_side.min(2) * 4)).min(98) as u8;
            WhaleFingerprint {
                signature: WhaleSignatureKind::LayeringSpoof,
                confidence_pct: confidence,
                cancel_to_fill_ratio,
                spread_offset_bps,
                size_variance_norm,
            }
        } else if spread_offset_bps <= 15.0 && duration_ms <= 3_500 && cancel_to_fill_ratio >= 5.0 {
            // HFT Market Maker Botu: Fiyata yapışık (< 15 bps), hızlı iptal döngüsü, yüksek iptal/işlem oranı
            let mut conf: u8 = 82;
            if spread_offset_bps <= 8.0 {
                conf = conf.saturating_add(6);
            }
            if duration_ms <= 1_500 {
                conf = conf.saturating_add(5);
            }
            if cancel_to_fill_ratio >= 15.0 {
                conf = conf.saturating_add(4);
            }
            WhaleFingerprint {
                signature: WhaleSignatureKind::HftMarketMaker,
                confidence_pct: conf.min(97),
                cancel_to_fill_ratio,
                spread_offset_bps,
                size_variance_norm,
            }
        } else {
            // Fırsatçı Spekülatif Bot
            let conf = if cancel_to_fill_ratio >= 10.0 { 85 } else { 78 };
            WhaleFingerprint {
                signature: WhaleSignatureKind::OpportunisticWhale,
                confidence_pct: conf,
                cancel_to_fill_ratio,
                spread_offset_bps,
                size_variance_norm,
            }
        }
    }

    /// Iceberg gizli emir gerçekleşmesi için kurumsal TWAP algoritma parmak izini hesaplar.
    pub fn fingerprint_iceberg(
        &self,
        visible_qty: f64,
        executed_qty: f64,
    ) -> WhaleFingerprint {
        let multiplier = if visible_qty > 0.0 {
            executed_qty / visible_qty
        } else {
            3.0
        };
        let conf = (72.0 + (multiplier * 4.5).clamp(0.0, 24.0)) as u8;
        WhaleFingerprint {
            signature: WhaleSignatureKind::InstitutionalTwap,
            confidence_pct: conf.clamp(75, 96),
            cancel_to_fill_ratio: 0.0,
            spread_offset_bps: 2.0,
            size_variance_norm: 0.02,
        }
    }

    /// Agresif piyasa baskını (Market Sweep) için algoritma parmak izini hesaplar.
    pub fn fingerprint_sweep(
        level_count: usize,
        duration_ms: u64,
        _total_usd: f64,
    ) -> WhaleFingerprint {
        if level_count >= 3 && duration_ms <= 400 {
            WhaleFingerprint {
                signature: WhaleSignatureKind::LayeringSpoof,
                confidence_pct: 91,
                cancel_to_fill_ratio: 0.0,
                spread_offset_bps: 1.0,
                size_variance_norm: 0.15,
            }
        } else {
            WhaleFingerprint {
                signature: WhaleSignatureKind::OpportunisticWhale,
                confidence_pct: 84,
                cancel_to_fill_ratio: 0.0,
                spread_offset_bps: 1.0,
                size_variance_norm: 0.25,
            }
        }
    }

    /// Ani OBI kayması için algoritma parmak izini hesaplar.
    pub fn fingerprint_obi(&self, delta: f64) -> WhaleFingerprint {
        WhaleFingerprint {
            signature: WhaleSignatureKind::OpportunisticWhale,
            confidence_pct: (70.0 + (delta.abs() * 20.0).clamp(0.0, 25.0)) as u8,
            cancel_to_fill_ratio: 0.0,
            spread_offset_bps: 0.0,
            size_variance_norm: 0.1,
        }
    }

    /// Yalnızca IDS günlük kayıtlarını temizler (`[c]` kısayolu için).
    pub fn clear_logs(&mut self) {
        self.logs.clear();
        self.active_sniper_plan = None;
        self.sweep_reclaim = SweepReclaimStage::Idle;
    }

    /// Parite değiştiğinde tüm izleme durumunu ve kayıtları sıfırlar.
    pub fn reset_all(&mut self) {
        self.logs.clear();
        self.tracked_walls.clear();
        self.iceberg_states.clear();
        self.last_obi_anchor = None;
        self.last_obi_alert_ms = None;
        self.active_sweep = None;
        self.last_sweep_alert_ms = None;
        self.depth_history_usd.clear();
        self.last_spoof_event = None;
        self.last_iceberg_event = None;
        self.last_sweep_event = None;
        self.current_regime = SpotRegimeState::default();
        self.shadow_alpha.reset();
        self.active_sniper_plan = None;
        self.sweep_reclaim = SweepReclaimStage::Idle;
        self.funding_drag.clear();
    }

    /// Mevcut sistem saatinden milisaniye hassasiyetli (`HH:MM:SS.mmm`) zaman damgası üretir.
    pub fn format_now_timestamp() -> String {
        Local::now().format("%H:%M:%S%.3f").to_string()
    }

    /// Yeni bir anomali kaydını en üste (en güncel ilk sırada olacak şekilde) ekler
    /// ve `max_logs` sınırını korur.
    pub fn push_record(&mut self, record: AnomalyRecord) {
        if self.logs.len() >= self.max_logs {
            self.logs.pop_back();
        }
        self.logs.push_front(record);
    }

    /// Başlangıç Snapshot'ı yüklendiğinde balina eşiğini aşan mevcut duvarları izlemeye alır.
    pub fn seed_from_orderbook(
        &mut self,
        book: &OrderBook,
        threshold_usd: f64,
        now_ms: u64,
    ) {
        self.tracked_walls.clear();
        self.iceberg_states.clear();

        for (&price_key, &qty) in &book.bids {
            let price = price_key.0;
            if price * qty >= threshold_usd {
                self.tracked_walls.insert(
                    (Side::Bid, price_key),
                    TrackedWall {
                        side: Side::Bid,
                        price,
                        peak_qty: qty,
                        current_qty: qty,
                        executed_qty: 0.0,
                        created_at_ms: now_ms,
                        last_updated_ms: now_ms,
                    },
                );
            }
        }

        for (&price_key, &qty) in &book.asks {
            let price = price_key.0;
            if price * qty >= threshold_usd {
                self.tracked_walls.insert(
                    (Side::Ask, price_key),
                    TrackedWall {
                        side: Side::Ask,
                        price,
                        peak_qty: qty,
                        current_qty: qty,
                        executed_qty: 0.0,
                        created_at_ms: now_ms,
                        last_updated_ms: now_ms,
                    },
                );
            }
        }
    }

    /// `OrderBook::apply_delta` tarafından döndürülen kademe değişimlerini (`LevelChange`) inceler
    /// ve **👻 Balina Spoofing (Sahte Duvar)** anomalilerini tespit eder.
    pub fn on_depth_changes(
        &mut self,
        changes: &[LevelChange],
        threshold_usd: f64,
        now_ms: u64,
        timestamp_label: &str,
    ) -> Vec<AnomalyRecord> {
        let mut detected = Vec::new();

        for change in changes {
            let side = Side::from(change.side);
            let price = change.price;
            if !price.is_finite()
                || price <= 0.0
                || !change.new_qty.is_finite()
                || change.new_qty < 0.0
            {
                continue;
            }
            let key = (side, OrderedPrice::new(price));
            let new_notional = price * change.new_qty;

            // Iceberg görünür miktarını güncelle; kademe tamamen tükendiyse sıfırla
            if change.new_qty > 0.0 {
                if let Some(ice) = self.iceberg_states.get_mut(&key) {
                    ice.visible_qty = change.new_qty;
                    ice.last_updated_ms = now_ms;
                }
            } else {
                self.iceberg_states.remove(&key);
            }

            // 1. Durum: Kademe zaten bir Balina Duvarı olarak izleniyorsa
            if let Some(mut wall) = self.tracked_walls.remove(&key) {
                if change.new_qty >= wall.peak_qty {
                    // Duvar daha da büyüdü
                    wall.peak_qty = change.new_qty;
                    wall.current_qty = change.new_qty;
                    wall.last_updated_ms = now_ms;
                    self.tracked_walls.insert(key, wall);
                    continue;
                }

                let total_drop = (wall.peak_qty - change.new_qty).max(0.0);
                let drop_ratio = if wall.peak_qty > 0.0 {
                    total_drop / wall.peak_qty
                } else {
                    0.0
                };

                // Duvarın önemli bir kısmı (%70+) silindiyse veya duvar eşik altına düştüyse
                if drop_ratio >= MIN_WALL_DROP_RATIO || new_notional < threshold_usd {
                    let pulled_qty = (total_drop - wall.executed_qty).max(0.0);
                    let pulled_notional_usd = pulled_qty * price;
                    let duration_ms = now_ms.saturating_sub(wall.created_at_ms);
                    let fill_rate_pct = if wall.peak_qty > 0.0 {
                        ((wall.executed_qty / wall.peak_qty) * 100.0).clamp(0.0, 100.0)
                    } else {
                        0.0
                    };

                    if pulled_notional_usd >= threshold_usd
                        && duration_ms <= self.max_spoof_duration_ms
                        && fill_rate_pct <= self.max_spoof_fill_rate_pct
                    {
                        let fingerprint = self.fingerprint_spoof(
                            side,
                            price,
                            pulled_qty,
                            wall.executed_qty,
                            duration_ms,
                            None,
                        );
                        let record = AnomalyRecord {
                            timestamp: timestamp_label.to_string(),
                            kind: AnomalyKind::Spoof {
                                side,
                                price,
                                pulled_qty,
                                notional_usd: pulled_notional_usd,
                                duration_ms,
                                fill_rate_pct,
                            },
                            fingerprint: Some(fingerprint),
                        };
                        self.last_spoof_event = Some((side, now_ms));
                        self.push_record(record.clone());
                        detected.push(record);
                    } else if new_notional >= threshold_usd {
                        // Spoof değil ama hala eşik üzerinde bir miktar kaldıysa yeni referansla izlemeye devam et
                        wall.peak_qty = change.new_qty;
                        wall.current_qty = change.new_qty;
                        wall.executed_qty = 0.0;
                        wall.created_at_ms = now_ms;
                        wall.last_updated_ms = now_ms;
                        self.tracked_walls.insert(key, wall);
                    }
                } else {
                    // Küçük kısmi azalma; duvar hala aktif
                    wall.current_qty = change.new_qty;
                    wall.last_updated_ms = now_ms;
                    self.tracked_walls.insert(key, wall);
                }
            } else if new_notional >= threshold_usd {
                // 2. Durum: Yeni bir Balina Duvarı tahtaya eklendi, izlemeye başla!
                self.tracked_walls.insert(
                    key,
                    TrackedWall {
                        side,
                        price,
                        peak_qty: change.new_qty,
                        current_qty: change.new_qty,
                        executed_qty: 0.0,
                        created_at_ms: now_ms,
                        last_updated_ms: now_ms,
                    },
                );
            }
        }

        self.prune_stale_state(now_ms);
        detected
    }

    /// Gerçekleşen anlık işlem (`aggTrade`) olayını işler:
    /// 1. İzlenen balina duvarlarının gerçek doluluk oranını (`executed_qty`) günceller.
    /// 2. Görünür derinliği aşan gizli **🧊 Buzdağı (Iceberg)** emirlerini tespit eder.
    pub fn on_trade(
        &mut self,
        price: f64,
        quantity: f64,
        is_buyer_maker: bool,
        current_visible_qty: f64,
        threshold_usd: f64,
        now_ms: u64,
        timestamp_label: &str,
    ) -> Option<AnomalyRecord> {
        if !price.is_finite() || price <= 0.0 || !quantity.is_finite() || quantity <= 0.0 {
            return None;
        }

        // Binance aggTrade kuralı:
        // - is_buyer_maker == true  -> Piyasa satış emri, tahtada bekleyen ALICI (BID) emrine çarptı.
        // - is_buyer_maker == false -> Piyasa alış emri, tahtada bekleyen SATICI (ASK) emrine çarptı.
        let resting_side = if is_buyer_maker { Side::Bid } else { Side::Ask };
        let key = (resting_side, OrderedPrice::new(price));

        // 1. Bu fiyat kademesinde izlenen bir Balina Duvarı varsa gerçekleşen işlem miktarını ekle
        if let Some(wall) = self.tracked_walls.get_mut(&key) {
            wall.executed_qty += quantity;
            wall.last_updated_ms = now_ms;
        }

        // 2. Iceberg (Buzdağı) Emir Tespiti
        let mut trigger_iceberg: Option<(f64, f64)> = None;

        if current_visible_qty > 0.0 {
            let state = self.iceberg_states.entry(key).or_insert_with(|| IcebergState {
                side: resting_side,
                price,
                visible_qty: current_visible_qty,
                executed_qty: 0.0,
                window_start_ms: now_ms,
                last_updated_ms: now_ms,
            });

            // Zaman penceresi dolduysa sıfırla
            if now_ms.saturating_sub(state.window_start_ms) > ICEBERG_WINDOW_MS {
                state.visible_qty = current_visible_qty;
                state.executed_qty = 0.0;
                state.window_start_ms = now_ms;
            }

            state.visible_qty = current_visible_qty;
            state.executed_qty += quantity;
            state.last_updated_ms = now_ms;

            let executed_notional_usd = state.executed_qty * price;
            if executed_notional_usd >= threshold_usd
                && state.executed_qty >= state.visible_qty * self.iceberg_multiplier
            {
                trigger_iceberg = Some((state.visible_qty, state.executed_qty));
            }
        }

        if let Some((vis_qty, exec_qty)) = trigger_iceberg {
            // Tekrar eden alarmları önlemek için ilgili kademenin sayacını sıfırla
            self.iceberg_states.remove(&key);
            let fingerprint = self.fingerprint_iceberg(vis_qty, exec_qty);
            let record = AnomalyRecord {
                timestamp: timestamp_label.to_string(),
                kind: AnomalyKind::Iceberg {
                    side: resting_side,
                    price,
                    visible_qty: vis_qty,
                    executed_qty: exec_qty,
                },
                fingerprint: Some(fingerprint),
            };
            self.last_iceberg_event = Some((resting_side, now_ms));
            self.push_record(record.clone());
            return Some(record);
        }

        // 3. Agresif Piyasa Baskını (Whale Market Sweep) Tespiti:
        // Kısa pencerede (<= 1500ms) birden fazla farklı kademeyi süpüren ve
        // toplamda balina eşiğini aşan agresif piyasa emirlerini tespit eder.
        let aggressor_side = if is_buyer_maker { Side::Ask } else { Side::Bid };
        let trade_notional = price * quantity;
        let price_key = OrderedPrice::new(price);

        let mut sweep_alert: Option<AnomalyRecord> = None;

        if let Some(cluster) = &mut self.active_sweep {
            if cluster.side == aggressor_side && now_ms.saturating_sub(cluster.start_ms) <= 1500 {
                cluster.last_ms = now_ms;
                cluster.price_end = price;
                if !cluster.prices_seen.contains(&price_key) {
                    cluster.prices_seen.push(price_key);
                }
                cluster.total_qty += quantity;
                cluster.total_usd += trade_notional;

                let level_count = cluster.prices_seen.len();
                let duration_ms = cluster.last_ms.saturating_sub(cluster.start_ms);

                let cooldown_ok = match self.last_sweep_alert_ms {
                    Some(last_alert) => now_ms.saturating_sub(last_alert) > 3_000,
                    None => true,
                };

                if level_count >= 3 && cluster.total_usd >= threshold_usd && cooldown_ok {
                    self.last_sweep_alert_ms = Some(now_ms);
                    let dur_clamped = duration_ms.max(1);
                    let sweep_total_usd = cluster.total_usd;
                    let fingerprint = Self::fingerprint_sweep(level_count, dur_clamped, sweep_total_usd);
                    sweep_alert = Some(AnomalyRecord {
                        timestamp: timestamp_label.to_string(),
                        kind: AnomalyKind::MarketSweep {
                            side: cluster.side,
                            price_start: cluster.price_start,
                            price_end: cluster.price_end,
                            total_qty: cluster.total_qty,
                            total_usd: cluster.total_usd,
                            duration_ms: dur_clamped,
                            level_count,
                        },
                        fingerprint: Some(fingerprint),
                    });
                }
            } else {
                // Yön değişti veya zaman aşımı oldu; yeni küme başlat
                self.active_sweep = Some(SweepCluster {
                    side: aggressor_side,
                    start_ms: now_ms,
                    last_ms: now_ms,
                    price_start: price,
                    price_end: price,
                    prices_seen: vec![price_key],
                    total_qty: quantity,
                    total_usd: trade_notional,
                });
            }
        } else {
            self.active_sweep = Some(SweepCluster {
                side: aggressor_side,
                start_ms: now_ms,
                last_ms: now_ms,
                price_start: price,
                price_end: price,
                prices_seen: vec![price_key],
                total_qty: quantity,
                total_usd: trade_notional,
            });
        }

        if let Some(alert) = sweep_alert {
            if let AnomalyKind::MarketSweep { side, .. } = alert.kind {
                self.last_sweep_event = Some((side, now_ms));
            }
            self.active_sweep = None;
            self.push_record(alert.clone());
            return Some(alert);
        }

        None
    }

    /// Canlı OBI değerini izler ve kısa sürede meydana gelen sert yön değişimlerini
    /// (**⚖️ Ani OBI Kayması**) tespit eder.
    pub fn on_obi_update(
        &mut self,
        current_obi: f64,
        now_ms: u64,
        timestamp_label: &str,
    ) -> Option<AnomalyRecord> {
        if !current_obi.is_finite() {
            return None;
        }

        let Some((anchor_obi, anchor_ms)) = self.last_obi_anchor else {
            self.last_obi_anchor = Some((current_obi, now_ms));
            return None;
        };

        // Pencere süresi (5 saniye) aşıldıysa referans noktasını güncelle
        if now_ms.saturating_sub(anchor_ms) > OBI_WINDOW_MS {
            self.last_obi_anchor = Some((current_obi, now_ms));
            return None;
        }

        // Aynı yönde daha uç bir değere ulaşıldıysa tepe/dip referansını güncelle
        if (anchor_obi >= 0.0 && current_obi > anchor_obi)
            || (anchor_obi <= 0.0 && current_obi < anchor_obi)
        {
            self.last_obi_anchor = Some((current_obi, now_ms));
            return None;
        }

        let delta = (current_obi - anchor_obi).abs();
        let cooldown_ok = self
            .last_obi_alert_ms
            .map(|last| now_ms.saturating_sub(last) >= OBI_ALERT_COOLDOWN_MS)
            .unwrap_or(true);

        if delta >= self.obi_shift_delta && cooldown_ok {
            self.last_obi_anchor = Some((current_obi, now_ms));
            self.last_obi_alert_ms = Some(now_ms);
            let fingerprint = self.fingerprint_obi(delta);
            let record = AnomalyRecord {
                timestamp: timestamp_label.to_string(),
                kind: AnomalyKind::ObiShift {
                    previous_obi: anchor_obi,
                    current_obi,
                },
                fingerprint: Some(fingerprint),
            };
            self.push_record(record.clone());
            return Some(record);
        }

        None
    }

    /// Uzun süreli çalışmalarda bellek sızıntısını önlemek için süresi geçmiş izleme kayıtlarını temizler.
    fn prune_stale_state(&mut self, now_ms: u64) {
        if self.tracked_walls.len() > MAX_TRACKED_LEVELS {
            self.tracked_walls
                .retain(|_, w| now_ms.saturating_sub(w.last_updated_ms) <= STALE_LEVEL_TTL_MS);
        }
        if self.iceberg_states.len() > MAX_TRACKED_LEVELS {
            self.iceberg_states
                .retain(|_, s| now_ms.saturating_sub(s.last_updated_ms) <= STALE_LEVEL_TTL_MS);
        }
    }

    /// İlk 10 alış ve satış kademesindeki toplam USD derinliğini hesaplar.
    pub fn calculate_top10_depth_usd(book: &OrderBook) -> f64 {
        let bid_usd: f64 = book
            .bids
            .iter()
            .rev()
            .take(10)
            .map(|(p, q)| p.0 * (*q))
            .sum();
        let ask_usd: f64 = book
            .asks
            .iter()
            .take(10)
            .map(|(p, q)| p.0 * (*q))
            .sum();
        bid_usd + ask_usd
    }

    /// Tarihsel derinlik penceresinin medyan USD değerini döndürür.
    pub fn median_top10_depth_usd(&self) -> f64 {
        if self.depth_history_usd.is_empty() {
            return 0.0;
        }
        let mut sorted: Vec<f64> = self
            .depth_history_usd
            .iter()
            .copied()
            .filter(|v| v.is_finite() && *v > 0.0)
            .collect();
        if sorted.is_empty() {
            return 0.0;
        }
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let mid = sorted.len() / 2;
        if sorted.len() % 2 == 1 {
            sorted[mid]
        } else {
            (sorted[mid - 1] + sorted[mid]) * 0.5
        }
    }

    /// Spot piyasa mikro yapı rejimini (`VacuumCascade`, `InstitutionalAbsorption`, `FlashThinning`,
    /// `TwoSidedConsolidation`) canlı L2 emir defteri, OBI, 60s CVD akışı ve son anomalilere göre sınıflandırır.
    pub fn evaluate_spot_regime(&mut self, book: &OrderBook, now_ms: u64) -> SpotRegimeState {
        let top10_depth_usd = Self::calculate_top10_depth_usd(book);
        let median_before = self.median_top10_depth_usd();

        if top10_depth_usd > 0.0 {
            if self.depth_history_usd.len() >= DEPTH_HISTORY_CAPACITY {
                self.depth_history_usd.pop_front();
            }
            self.depth_history_usd.push_back(top10_depth_usd);
        }

        let median_depth_usd = if median_before > 0.0 {
            median_before
        } else {
            self.median_top10_depth_usd()
        };

        let obi = book.calculate_obi(10);
        let (buy_ratio_pct, _sell_ratio_pct) = book.cvd.rolling_60s_ratio(now_ms);
        let recent_vol_usd = book.cvd.total_buy_usd + book.cvd.total_sell_usd;

        // 1. Öncelik: 💥 LİKİDİTE VAKUMU & BASKIN (Vacuum Cascade)
        // Yakın zamanda agresif bir Market Sweep gerçekleştiyse VEYA pasif bir Spoof kalesi
        // aniden çekilirken karşı yönde güçlü agresif baskın / OBI kırılımı oluştuysa.
        let recent_sweep = self.last_sweep_event.and_then(|(side, ts)| {
            if now_ms.saturating_sub(ts) <= REGIME_ACTIVE_TTL_MS {
                Some(side)
            } else {
                None
            }
        });
        let recent_spoof_vacuum = self.last_spoof_event.and_then(|(spoof_side, ts)| {
            if now_ms.saturating_sub(ts) <= REGIME_ACTIVE_TTL_MS {
                // Ask kalesi çekilip alıcılar (OBI > 0.35 veya Buy Ratio > %65) tahtaya saldırıyorsa -> Alım Vakumu
                if spoof_side == Side::Ask && (obi >= 0.35 || buy_ratio_pct >= 65.0) {
                    return Some(Side::Bid);
                }
                // Bid kalesi çekilip satıcılar (OBI < -0.35 veya Buy Ratio < %35) saldırıyorsa -> Satış Vakumu
                if spoof_side == Side::Bid && (obi <= -0.35 || buy_ratio_pct <= 35.0) {
                    return Some(Side::Ask);
                }
            }
            None
        });

        // 2. Öncelik: 🛡️ GİZLİ KURUMSAL EMİLİM (Institutional Absorption)
        // Yakın zamanda bir Iceberg gizli emir tespit edildiyse VEYA OBI ile CVD arasında
        // belirgin kurumsal emilim uyuşmazlığı (Divergence) varsa:
        // - Dirençte Satış (Ask Absorption): Agresif alıcı oranı yüksek (>= %65) olmasına rağmen
        //   satış duvarı erimiyor ve pasif Ask baskısı (OBI <= -0.25) fiyatı bastırıyor.
        // - Destekte Alış (Bid Absorption): Agresif satıcı oranı yüksek (Buy <= %35) olmasına rağmen
        //   alış duvarı erimiyor ve pasif Bid baskısı (OBI >= +0.25) fiyatı tutuyor.
        let recent_iceberg = self.last_iceberg_event.and_then(|(resting_side, ts)| {
            if now_ms.saturating_sub(ts) <= REGIME_ACTIVE_TTL_MS {
                Some(resting_side)
            } else {
                None
            }
        });
        let divergence_absorption = if recent_vol_usd > 0.0 {
            if buy_ratio_pct >= 65.0 && obi <= -0.25 {
                Some(Side::Ask)
            } else if buy_ratio_pct <= 35.0 && obi >= 0.25 {
                Some(Side::Bid)
            } else {
                None
            }
        } else {
            None
        };

        // 3. Öncelik: 🕳️ ANİ DERİNLİK ÇÖKMESİ (Flash Thinning)
        // İlk 10 kademedeki toplam derinlik tarihsel medyanın %25 altına indiyse.
        let is_flash_thinning = self.depth_history_usd.len() >= 5
            && median_depth_usd > 0.0
            && top10_depth_usd > 0.0
            && top10_depth_usd < median_depth_usd * 0.25;

        let kind = if let Some(sweep_side) = recent_sweep.or(recent_spoof_vacuum) {
            SpotRegimeKind::VacuumCascade { side: sweep_side }
        } else if let Some(abs_side) = recent_iceberg.or(divergence_absorption) {
            SpotRegimeKind::InstitutionalAbsorption { side: abs_side }
        } else if is_flash_thinning {
            let ratio_pct = ((top10_depth_usd / median_depth_usd) * 100.0)
                .round()
                .clamp(1.0, 24.0) as u8;
            SpotRegimeKind::FlashThinning {
                depth_ratio_pct: ratio_pct,
            }
        } else {
            SpotRegimeKind::TwoSidedConsolidation
        };

        let state = SpotRegimeState {
            kind,
            updated_at_ms: now_ms,
            top10_depth_usd,
            median_depth_usd,
            obi,
            buy_ratio_pct,
        };
        self.current_regime = state;

        // Faz 38.1: Rejim ve mikro-volatilite sönümlendiyse günlük şalter kilidini akıllıca aç
        self.kelly_vault
            .on_regime_tick(book.realized_micro_volatility_bps(), kind, now_ms);
        state
    }

    /// En son tespit edilen Iceberg emilimi tarafını ve zaman damgasını döndürür.
    pub fn last_iceberg_event(&self) -> Option<(Side, u64)> {
        self.last_iceberg_event
    }

    /// Faz 21: Belirli bir fiyat kademesindeki duvarın "Sahte Kale" (Spoof yemi) olmadığını,
    /// en az `10+ saniye` (`>= 10_000 ms`) tahtada hayatta kaldığını VE kısmi işlem gördüğünü
    /// (`executed_qty > 0.0`) doğrular. Doğrulanmışsa kalenin yaşını (`age_ms`) döndürür.
    pub fn is_verified_armor_wall(&self, side: Side, price: f64, now_ms: u64) -> Option<u64> {
        let key = (side, OrderedPrice::new(price));
        let wall = self.tracked_walls.get(&key)?;
        let age_ms = now_ms.saturating_sub(wall.created_at_ms);
        if age_ms >= 10_000 && wall.executed_qty > 0.0 {
            Some(age_ms)
        } else {
            None
        }
    }

    /// İlgili yönde (`Side::Bid` = Destek, `Side::Ask` = Direnç) doğrulanmış (`>= 10s` + kısmi işlem görmüş)
    /// en güçlü kurumsal kale zırhını `(price, age_ms)` olarak bulur.
    fn find_verified_armor_on_side(&self, side: Side, now_ms: u64) -> Option<(f64, u64)> {
        self.tracked_walls
            .values()
            .filter(|w| {
                w.side == side
                    && now_ms.saturating_sub(w.created_at_ms) >= 10_000
                    && w.executed_qty > 0.0
                    && w.current_qty > 0.0
            })
            .max_by(|a, b| {
                (a.price * a.current_qty)
                    .partial_cmp(&(b.price * b.current_qty))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|w| (w.price, now_ms.saturating_sub(w.created_at_ms)))
    }

    /// Faz 33.2: Komisyon & Kayma Sonrası Net R:R Ön-Onay Hesaplayıcısı (Pre-Trade Realized R:R Gate).
    /// Giriş Taker Komisyonu (%0.05 = 5.0 bps) + Stop Taker Komisyonu (%0.05 = 5.0 bps) +
    /// Beklenen Kayma (σ_micro * 1.5 bps) düşüldükten sonra net R:R hesaplar.
    ///
    /// Net Risk (bps) = Raw Stop Distance (bps) + Stop Taker Komisyonu (5.0 bps) + Beklenen Kayma (σ_micro * 1.5 bps)
    /// Net Reward (bps) = max(0.0, Raw Reward Distance (bps) - Giriş Taker Komisyonu (5.0 bps) - Çıkış Taker Komisyonu (5.0 bps))
    /// Net R:R = Net Reward / Net Risk
    pub fn calculate_realized_net_rr(
        raw_reward_bps: f64,
        raw_risk_bps: f64,
        sigma_micro_bps: f64,
        entry_taker_fee_bps: f64,
        stop_taker_fee_bps: f64,
    ) -> f64 {
        Self::calculate_realized_net_rr_with_costs(
            raw_reward_bps,
            raw_risk_bps,
            sigma_micro_bps * 1.5,
            entry_taker_fee_bps,
            stop_taker_fee_bps,
            0.0,
        )
    }

    /// Faz 37: Kaskad kayması ve fonlama maliyeti dahil net R:R.
    ///
    /// Net Ödül = Ham Ödül − Giriş Komisyonu − Çıkış Komisyonu − Fonlama
    /// Net Risk = Ham Risk + Stop Komisyonu + Beklenen Stop Kayması + Fonlama
    /// (Fonlama, pozisyon hangi yönden kapanırsa kapansın tutma süresince ödenir; iki tarafa da eklenir.)
    pub fn calculate_realized_net_rr_with_costs(
        raw_reward_bps: f64,
        raw_risk_bps: f64,
        expected_stop_slippage_bps: f64,
        entry_taker_fee_bps: f64,
        stop_taker_fee_bps: f64,
        funding_drag_bps: f64,
    ) -> f64 {
        let slippage = expected_stop_slippage_bps.max(0.0);
        let funding = funding_drag_bps.max(0.0);
        let total_taker_fee_bps = entry_taker_fee_bps.max(0.0) + stop_taker_fee_bps.max(0.0);
        let net_reward_bps = (raw_reward_bps - total_taker_fee_bps - funding).max(0.0);
        let realized_risk_bps =
            raw_risk_bps.max(1e-6) + stop_taker_fee_bps.max(0.0) + slippage + funding;
        if realized_risk_bps <= 1e-6 {
            0.0
        } else {
            net_reward_bps / realized_risk_bps
        }
    }

    /// Faz 37.1: Stop seviyesinin ötesindeki görünür derinlikten 10 kademelik şelale kaymasını (bps) tahmin eder.
    /// Stop seviyesi görünür tahtanın dışında kalıyorsa `None` döner.
    pub fn estimate_stop_cascade_slippage_bps(
        book: &OrderBook,
        direction: Side,
        stop_price: f64,
        our_notional_usd: f64,
        intensity: f64,
    ) -> Option<f64> {
        if !stop_price.is_finite() || stop_price <= 0.0 {
            return None;
        }
        // Long stopu Bid tahtasına satar (stop ve altı), Short stopu Ask tahtasından alır (stop ve üstü)
        let to_level = |(k, &quantity): (&OrderedPrice, &f64)| PriceLevel {
            price: k.0,
            quantity,
            notional_usd: k.0 * quantity,
            is_whale_wall: false,
        };
        let pivot = OrderedPrice::new(stop_price);
        let levels: Vec<PriceLevel> = match direction {
            Side::Bid => book
                .bids
                .range(..=pivot)
                .rev()
                .take(CASCADE_DEPTH_LEVELS)
                .map(to_level)
                .collect(),
            Side::Ask => book
                .asks
                .range(pivot..)
                .take(CASCADE_DEPTH_LEVELS)
                .map(to_level)
                .collect(),
        };
        if levels.is_empty() {
            return None;
        }
        let model = CascadeSlippageMultiplier::default().with_intensity(intensity);
        Some(
            model
                .simulate_stop_exit(direction, stop_price, our_notional_usd.max(1.0), &levels)
                .slippage_bps,
        )
    }

    /// Faz 21: Tek bir yön (`Side::Bid` = LONG veya `Side::Ask` = SHORT) için
    /// 5-Faktörlü Kurumsal Konfluens puanını, `2.5 * sigma_micro` Stop-Hunt korumalı SL'yi
    /// ve karşı kale (`Kale - 2 tick`) Likidite Boşluğu R:R planını hesaplar.
    fn build_candidate_plan(
        &self,
        direction: Side,
        book: &OrderBook,
        lead_lag_confirms: bool,
        now_ms: u64,
    ) -> Option<SniperTradePlan> {
        let (best_bid, _) = book.best_bid()?;
        let (best_ask, _) = book.best_ask()?;
        if best_bid <= 0.0 || best_ask < best_bid {
            return None;
        }
        let is_long = direction == Side::Bid;
        let entry_price = if is_long { best_ask } else { best_bid };

        // 1. Faktör: Manipülasyon Kanıtı (+30p)
        // Karşı tarafta `👻 Spoof` duvarının çekilmesi veya aynı yönde `🧊 Iceberg` emilimi (son 30s içinde)
        const SIGNAL_TTL_MS: u64 = 30_000;
        let counter_side = if is_long { Side::Ask } else { Side::Bid };
        let has_counter_spoof = self
            .last_spoof_event
            .map(|(s, ts)| s == counter_side && now_ms.saturating_sub(ts) <= SIGNAL_TTL_MS)
            .unwrap_or(false);
        let has_same_iceberg = self
            .last_iceberg_event
            .map(|(s, ts)| s == direction && now_ms.saturating_sub(ts) <= SIGNAL_TTL_MS)
            .unwrap_or(false);
        let has_confirmed_reclaim = matches!(
            self.sweep_reclaim,
            SweepReclaimStage::Stage3MicroBosReclaim {
                direction: d,
                confirmed_at_ms,
                ..
            } if d == direction && now_ms.saturating_sub(confirmed_at_ms) <= SIGNAL_TTL_MS
        );
        let manipulation_pts = if has_counter_spoof || has_same_iceberg || has_confirmed_reclaim {
            30
        } else {
            0
        };

        // 2. Faktör: Agresif Akış Onayı (+25p)
        // `💥 Market Sweep` veya 60s `CVD` alıcı/satıcı oranının >= %65 ile yönü desteklemesi
        let (buy_pct, sell_pct) = book.cvd.rolling_60s_ratio(now_ms);
        let has_sweep = self
            .last_sweep_event
            .map(|(s, ts)| s == direction && now_ms.saturating_sub(ts) <= SIGNAL_TTL_MS)
            .unwrap_or(false);
        let cvd_supports = if is_long {
            buy_pct >= 65.0
        } else {
            sell_pct >= 65.0
        };
        let flow_pts = if has_sweep || cvd_supports { 25 } else { 0 };

        // 3. Faktör: Doğrulanmış Kale Zırhı (+20p)
        // Sadece tahtada en az `10+ saniye` hayatta kalmış ve kısmi işlem görmüş kurumsal kale!
        let clusters = book.find_liquidity_fortresses(50);
        let own_cluster_fortress = if is_long {
            clusters.support
        } else {
            clusters.resistance
        };
        let opposing_cluster_fortress = if is_long {
            clusters.resistance
        } else {
            clusters.support
        };

        let verified_armor = own_cluster_fortress
            .and_then(|f| {
                self.is_verified_armor_wall(direction, f.price, now_ms)
                    .map(|age| (f.price, age))
            })
            .or_else(|| self.find_verified_armor_on_side(direction, now_ms));

        let (fortress_pts, armor_wall_price, armor_wall_age_ms) = match verified_armor {
            Some((price, age_ms)) => (20, Some(price), age_ms),
            None => (
                0,
                own_cluster_fortress.map(|f| f.price),
                own_cluster_fortress
                    .and_then(|f| {
                        self.tracked_walls
                            .get(&(direction, OrderedPrice::new(f.price)))
                            .map(|w| now_ms.saturating_sub(w.created_at_ms))
                    })
                    .unwrap_or(0),
            ),
        };

        // 4. Faktör: Çapraz Borsa Öncülüğü (+15p)
        let lead_lag_pts = if lead_lag_confirms { 15 } else { 0 };

        // 5. Faktör: Mikro Yapı Rejimi Uyumu (+10p)
        let regime_matches = matches!(
            self.current_regime.kind,
            SpotRegimeKind::VacuumCascade { side } | SpotRegimeKind::InstitutionalAbsorption { side }
                if side == direction
        ) || has_confirmed_reclaim;
        let regime_pts = if regime_matches { 10 } else { 0 };

        let breakdown = ConfluenceBreakdown {
            manipulation_pts,
            flow_pts,
            fortress_pts,
            lead_lag_pts,
            regime_pts,
        };
        let score = breakdown.total_score();

        // 21.2: Mikro-Volatilite (σ_micro) Uyarlamalı Stop-Hunt Korumalı Stop-Loss
        // Kalenin arkasına son 60s mikro-volatilitenin 2.5x katı tampon bırakılır (minimum 12 bps).
        let sigma_micro_bps = book.realized_micro_volatility_bps();
        let buffer_bps = (2.5 * sigma_micro_bps).max(12.0);
        let anchor_price = armor_wall_price.unwrap_or(if is_long { best_bid } else { best_ask });

        let stop_loss_price = if is_long {
            let candidate_sl = anchor_price * (1.0 - buffer_bps / 10_000.0);
            candidate_sl.min(entry_price * (1.0 - 0.0010))
        } else {
            let candidate_sl = anchor_price * (1.0 + buffer_bps / 10_000.0);
            candidate_sl.max(entry_price * (1.0 + 0.0010))
        };

        let risk_abs = (entry_price - stop_loss_price).abs().max(entry_price * 0.0005);
        let stop_distance_bps = (risk_abs / entry_price) * 10_000.0;

        // 21.2: Gerçekçi Likidite Boşluğu Hedefleri (TP1 & TP2) — `Karşı Kale - 2 tick`
        let tick = book.estimated_tick_size();
        let opposing_wall_price = opposing_cluster_fortress.map(|f| f.price);

        // Faz 37.1: Stop anındaki beklenen kayma = max(1.5σ, stop ötesindeki 10 kademelik şelale tahmini)
        let cascade_intensity =
            CascadeSlippageMultiplier::intensity_for_regime(self.current_regime.kind, direction);
        let reference_notional_usd =
            self.kelly_vault.current_equity_usd * self.kelly_vault.max_effective_leverage;
        let cascade_slippage_bps = Self::estimate_stop_cascade_slippage_bps(
            book,
            direction,
            stop_loss_price,
            reference_notional_usd,
            cascade_intensity,
        )
        .unwrap_or(0.0);
        let expected_stop_slippage_bps = (sigma_micro_bps * 1.5).max(cascade_slippage_bps);

        // Karşı kale yoksa veya ters taraftaysa: kaskad dahil 2.5 net R:R hedefleyen sentetik TP2
        let synthetic_targets = || {
            let realized_risk = stop_distance_bps + 5.0 + expected_stop_slippage_bps;
            let raw_reward_bps = (realized_risk * 2.5) + 10.0;
            let reward_abs = (raw_reward_bps / 10_000.0) * entry_price;
            let (tp1, tp2) = if is_long {
                (entry_price + risk_abs * 1.8, entry_price + reward_abs)
            } else {
                (entry_price - risk_abs * 1.8, entry_price - reward_abs)
            };
            (tp1, tp2, raw_reward_bps)
        };

        let (tp1_price, tp2_price, raw_reward_bps) = match opposing_wall_price {
            Some(opp_price) if is_long && opp_price > entry_price => {
                let void_tp2 = (opp_price - 2.0 * tick).max(entry_price + tick);
                let reward_abs = (void_tp2 - entry_price).max(0.0);
                let tp1_offset = (risk_abs * 1.8).min(reward_abs * 0.65);
                (entry_price + tp1_offset, void_tp2, reward_abs / entry_price * 10_000.0)
            }
            Some(opp_price) if !is_long && opp_price < entry_price => {
                let void_tp2 = (opp_price + 2.0 * tick).min(entry_price - tick);
                let reward_abs = (entry_price - void_tp2).max(0.0);
                let tp1_offset = (risk_abs * 1.8).min(reward_abs * 0.65);
                (entry_price - tp1_offset, void_tp2, reward_abs / entry_price * 10_000.0)
            }
            _ => synthetic_targets(),
        };

        // Faz 37.2: Beklenen tutma süresi boyunca ödenecek fonlamayı peşinen düş
        const ENTRY_TAKER_FEE_BPS: f64 = 5.0;
        const STOP_TAKER_FEE_BPS: f64 = 5.0;
        let net_reward_before_funding_bps =
            (raw_reward_bps - ENTRY_TAKER_FEE_BPS - STOP_TAKER_FEE_BPS).max(0.0);
        let funding = self.funding_drag.assess(
            direction,
            raw_reward_bps,
            net_reward_before_funding_bps,
            now_ms,
        );
        let net_rr = Self::calculate_realized_net_rr_with_costs(
            raw_reward_bps,
            stop_distance_bps,
            expected_stop_slippage_bps,
            ENTRY_TAKER_FEE_BPS,
            STOP_TAKER_FEE_BPS,
            funding.drag_bps,
        );

        // Faz 37.2: Fonlama net kârı eziyorsa, Faz 33.2: Net R:R < 2.0 ise işlemi veto et
        let status = if score >= 55 && funding.crushes_profit {
            SniperPlanStatus::VetoedFundingDrag
        } else if score >= 55 && net_rr < 2.0 {
            SniperPlanStatus::VetoedLowRr
        } else if score >= 80 && net_rr >= 2.0 {
            SniperPlanStatus::ActiveAPlus
        } else {
            SniperPlanStatus::Monitoring
        };

        Some(SniperTradePlan {
            direction,
            score,
            breakdown,
            status,
            entry_price,
            stop_loss_price,
            stop_distance_bps,
            sigma_micro_bps,
            tp1_price,
            tp2_price,
            net_rr,
            expected_stop_slippage_bps,
            funding_drag_bps: funding.drag_bps,
            expected_hold_ms: funding.expected_hold_ms,
            armor_wall_price,
            armor_wall_age_ms,
            opposing_wall_price,
            updated_at_ms: now_ms,
        })
    }

    /// Faz 21: Canlı L2 tahtası, 5-faktörlü kurumsal konfluens, doğrulanmış kale zırhı (`>= 10s`)
    /// ve karşı kale Likidite Boşluğu (`Liquidity Void`) R:R analizini çalıştırarak
    /// en güçlü `SniperTradePlan` kurulumunu günceller.
    pub fn evaluate_sniper_confluence(
        &mut self,
        book: &OrderBook,
        lead_lag_long_ok: bool,
        lead_lag_short_ok: bool,
        now_ms: u64,
    ) -> Option<SniperTradePlan> {
        let long_plan = self.build_candidate_plan(Side::Bid, book, lead_lag_long_ok, now_ms);
        let short_plan = self.build_candidate_plan(Side::Ask, book, lead_lag_short_ok, now_ms);

        let chosen = match (long_plan, short_plan) {
            (Some(l), Some(s)) => {
                if l.score > s.score || (l.score == s.score && l.net_rr >= s.net_rr) {
                    Some(l)
                } else {
                    Some(s)
                }
            }
            (Some(l), None) => Some(l),
            (None, Some(s)) => Some(s),
            (None, None) => None,
        };

        if let Some(plan) = chosen {
            if plan.score >= 55 {
                self.active_sniper_plan = Some(plan.clone());
                return Some(plan);
            }
        }
        self.active_sniper_plan = None;
        None
    }

    /// Faz 23: 3-Aşamalı `"Sweep -> Emilim -> Mikro-BOS"` Doğrulayıcı ve Isınma Korumalı (`Warm-Up Gated`)
    /// `🧲 VWAP MIKNATIS DÖNÜŞÜ` motoru.
    ///
    /// - **1. Aşama (`Stage1LiquiditySweep`):** Seans dibi (`prior_session_low`) veya tepesi (`prior_session_high`)
    ///   delindiğinde tetiklenir. Bu aşamada **ASLA erken giriş sinyali üretilmez** ("düşen bıçağı tutma" koruması).
    /// - **2. Aşama (`Stage2InstitutionalAbsorption`):** Kırılım noktasında `🧊 Iceberg` emilimi veya
    ///   karşıt `OBI / CVD` kurumsal emilim uyumsuzluğu tespit edildiğinde geçilir.
    /// - **3. Aşama (`Stage3MicroBosReclaim`):** Fiyat süpürülen seviyenin içine geri dönüp (`Reclaim`)
    ///   ilk karşıt kademeyi agresif hacimle kırdığında (`Micro-BOS`) onaylanır! Eğer süpürme ısınmış
    ///   Rolling VWAP'ın `±2σ` bandı dışındayken gerçekleştiyse **`🧲 VWAP MIKNATIS DÖNÜŞÜ`** olarak işaretlenir.
    pub fn evaluate_sweep_reclaim(
        &mut self,
        book: &OrderBook,
        trade_price: f64,
        is_buyer_maker: bool,
        now_ms: u64,
    ) -> SweepReclaimStage {
        if !trade_price.is_finite() || trade_price <= 0.0 {
            return self.sweep_reclaim;
        }

        const STAGE_TTL_MS: u64 = 90_000;
        let vwap_snap = book.session_vwap.snapshot(now_ms);
        let is_below_lower_2sigma = vwap_snap
            .map(|s| s.is_warmed_up && trade_price <= s.lower_2sigma)
            .unwrap_or(false);
        let is_above_upper_2sigma = vwap_snap
            .map(|s| s.is_warmed_up && trade_price >= s.upper_2sigma)
            .unwrap_or(false);

        let has_recent_iceberg_on = |side: Side, since_ms: u64| -> bool {
            self.last_iceberg_event
                .map(|(s, ts)| s == side && ts >= since_ms)
                .unwrap_or(false)
        };
        let obi = book.calculate_obi(10);

        match self.sweep_reclaim {
            SweepReclaimStage::Idle => {
                if let Some(prior_low) = book
                    .session_vwap
                    .prior_session_low
                    .filter(|&val| trade_price < val)
                {
                    self.sweep_reclaim = SweepReclaimStage::Stage1LiquiditySweep {
                        direction: Side::Bid,
                        swept_level: prior_low,
                        extreme_price: trade_price,
                        swept_at_ms: now_ms,
                        outside_2sigma: is_below_lower_2sigma,
                    };
                } else if let Some(prior_high) = book
                    .session_vwap
                    .prior_session_high
                    .filter(|&val| trade_price > val)
                {
                    self.sweep_reclaim = SweepReclaimStage::Stage1LiquiditySweep {
                        direction: Side::Ask,
                        swept_level: prior_high,
                        extreme_price: trade_price,
                        swept_at_ms: now_ms,
                        outside_2sigma: is_above_upper_2sigma,
                    };
                }
            }
            SweepReclaimStage::Stage1LiquiditySweep {
                direction,
                swept_level,
                extreme_price,
                swept_at_ms,
                outside_2sigma,
            } => {
                if now_ms.saturating_sub(swept_at_ms) > STAGE_TTL_MS {
                    self.sweep_reclaim = SweepReclaimStage::Idle;
                    return self.sweep_reclaim;
                }
                let new_extreme = if direction == Side::Bid {
                    extreme_price.min(trade_price)
                } else {
                    extreme_price.max(trade_price)
                };
                let new_outside = outside_2sigma
                    || (direction == Side::Bid && is_below_lower_2sigma)
                    || (direction == Side::Ask && is_above_upper_2sigma);

                let absorbed = has_recent_iceberg_on(direction, swept_at_ms)
                    || self.current_regime.kind
                        == SpotRegimeKind::InstitutionalAbsorption { side: direction }
                    || (direction == Side::Bid && obi >= 0.25)
                    || (direction == Side::Ask && obi <= -0.25);

                if absorbed {
                    self.sweep_reclaim = SweepReclaimStage::Stage2InstitutionalAbsorption {
                        direction,
                        swept_level,
                        extreme_price: new_extreme,
                        absorbed_at_ms: now_ms,
                        outside_2sigma: new_outside,
                    };
                } else {
                    self.sweep_reclaim = SweepReclaimStage::Stage1LiquiditySweep {
                        direction,
                        swept_level,
                        extreme_price: new_extreme,
                        swept_at_ms,
                        outside_2sigma: new_outside,
                    };
                }
            }
            SweepReclaimStage::Stage2InstitutionalAbsorption {
                direction,
                swept_level,
                extreme_price,
                absorbed_at_ms,
                outside_2sigma,
            } => {
                if now_ms.saturating_sub(absorbed_at_ms) > STAGE_TTL_MS {
                    self.sweep_reclaim = SweepReclaimStage::Idle;
                    return self.sweep_reclaim;
                }
                let new_extreme = if direction == Side::Bid {
                    extreme_price.min(trade_price)
                } else {
                    extreme_price.max(trade_price)
                };
                let new_outside = outside_2sigma
                    || (direction == Side::Bid && is_below_lower_2sigma)
                    || (direction == Side::Ask && is_above_upper_2sigma);

                // 3. Adım: Mikro Yapı Kırılımı (Micro-BOS / Reclaim)
                // Fiyat süpürülen seviyenin içine agresif karşıt emirle geri dönmeli!
                let micro_bos_reclaimed = if direction == Side::Bid {
                    !is_buyer_maker && trade_price > swept_level
                } else {
                    is_buyer_maker && trade_price < swept_level
                };

                if micro_bos_reclaimed {
                    let vwap_target = vwap_snap.filter(|s| s.is_warmed_up).map(|s| s.vwap);
                    self.sweep_reclaim = SweepReclaimStage::Stage3MicroBosReclaim {
                        direction,
                        swept_level,
                        extreme_price: new_extreme,
                        reclaim_price: trade_price,
                        confirmed_at_ms: now_ms,
                        is_vwap_magnet: new_outside,
                        vwap_target,
                    };
                } else {
                    self.sweep_reclaim = SweepReclaimStage::Stage2InstitutionalAbsorption {
                        direction,
                        swept_level,
                        extreme_price: new_extreme,
                        absorbed_at_ms,
                        outside_2sigma: new_outside,
                    };
                }
            }
            SweepReclaimStage::Stage3MicroBosReclaim {
                direction,
                swept_level,
                confirmed_at_ms,
                ..
            } => {
                // Onaylanan dönüş sinyali süresi dolduysa veya fiyat tekrar kırılım seviyesini kaybettiyse sıfırla
                let invalidated = if direction == Side::Bid {
                    trade_price < swept_level
                } else {
                    trade_price > swept_level
                };
                if now_ms.saturating_sub(confirmed_at_ms) > 30_000 || invalidated {
                    self.sweep_reclaim = SweepReclaimStage::Idle;
                }
            }
        }

        self.sweep_reclaim
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_whale_spoofing_detected_when_pulled_quickly_with_zero_fill() {
        let mut detector = AnomalyDetector::new(50);
        let threshold_usd = 500_000.0;

        // 1. Adım: 68,445.00 ASK kademesine 142.5 BTC (~$9.75M) devasa satış duvarı konuluyor (t = 1000ms)
        let place_wall = vec![LevelChange {
            side: BookSide::Ask,
            price: 68_445.0,
            previous_qty: 3.3,
            new_qty: 145.8,
        }];
        let alerts = detector.on_depth_changes(&place_wall, threshold_usd, 1_000, "01:02:11.082");
        assert!(alerts.is_empty(), "Duvar ilk konulduğunda alarm üretilmemeli");

        // 2. Adım: 320ms sonra (t = 1320ms) hiç işlem görmeden (Fill rate: %0.0) duvar çekiliyor!
        let pull_wall = vec![LevelChange {
            side: BookSide::Ask,
            price: 68_445.0,
            previous_qty: 145.8,
            new_qty: 3.3,
        }];
        let alerts = detector.on_depth_changes(&pull_wall, threshold_usd, 1_320, "01:02:11.402");
        assert_eq!(alerts.len(), 1, "Spoof alarmı üretilmeli");

        let record = &alerts[0];
        assert_eq!(record.timestamp, "01:02:11.402");
        assert_eq!(record.kind.headline(), "👻 SPOOF TESPİT EDİLDİ (ASK)");
        assert!(record.kind.detail_primary().contains("142.5 BTC"));
        assert!(record.kind.detail_primary().contains("320ms'de çekildi"));
        assert_eq!(
            record.kind.detail_secondary(),
            "Doluluk: 0.0% -> Yükseliş Tuzağı!"
        );
    }

    #[test]
    fn test_wall_consumed_by_real_trades_is_not_flagged_as_spoof() {
        let mut detector = AnomalyDetector::new(50);
        let threshold_usd = 500_000.0;

        // 68,445.00 ASK kademesine 20.0 BTC (~$1.36M) duvar konuluyor
        detector.on_depth_changes(
            &[LevelChange {
                side: BookSide::Ask,
                price: 68_445.0,
                previous_qty: 0.0,
                new_qty: 20.0,
            }],
            threshold_usd,
            1_000,
            "01:00:00.000",
        );

        // Duvarın 19.0 BTC'lik kısmı gerçek alıcılar tarafından satın alınıyor (is_buyer_maker = false -> Ask yendi)
        detector.on_trade(
            68_445.0,
            19.0,
            false,
            1.0,
            threshold_usd,
            1_150,
            "01:00:00.150",
        );

        // Kademe 0.0'a düşüyor (çünkü gerçek işlemle tükendi, doluluk %95!)
        let alerts = detector.on_depth_changes(
            &[LevelChange {
                side: BookSide::Ask,
                price: 68_445.0,
                previous_qty: 20.0,
                new_qty: 0.0,
            }],
            threshold_usd,
            1_200,
            "01:00:00.200",
        );

        assert!(
            alerts.is_empty(),
            "Gerçek işlemle dolan emir Spoof olarak işaretlenmemeli!"
        );
    }

    #[test]
    fn test_iceberg_order_detected_when_executed_exceeds_visible_depth() {
        let mut detector = AnomalyDetector::new(50);
        let threshold_usd = 500_000.0;

        // README örneği: 68,439.50 BID kademesinde görünür derinlik sadece 2.1 BTC iken
        // toplam 38.4 BTC satış işlemi emiliyor (is_buyer_maker = true -> Resting Bid emiyor)
        let record = detector
            .on_trade(
                68_439.50,
                38.4,
                true,
                2.1,
                threshold_usd,
                2_000,
                "01:01:45.110",
            )
            .expect("Iceberg emri tespit edilmeli");

        assert_eq!(record.timestamp, "01:01:45.110");
        assert_eq!(record.kind.headline(), "🧊 ICEBERG TESPİT EDİLDİ (BID)");
        assert_eq!(
            record.kind.detail_primary(),
            "└─ Görünür: 2.1 BTC | Gerçekleşen: 38.4 BTC"
        );
        assert_eq!(
            record.kind.detail_secondary(),
            "Gizli alıcı satış baskısını emiyor."
        );
    }

    #[test]
    fn test_obi_shift_detected_on_rapid_reversal() {
        let mut detector = AnomalyDetector::new(50);

        // Başlangıç OBI: +0.45 (Yükseliş baskısı)
        assert!(detector.on_obi_update(0.45, 1_000, "01:05:00.000").is_none());

        // 800ms içinde OBI -0.64'e çöküyor (|ΔOBI| = 1.09 >= 0.70)
        let shift = detector
            .on_obi_update(-0.64, 1_800, "01:05:00.800")
            .expect("Ani OBI kayması tespit edilmeli");

        assert_eq!(shift.kind.headline(), "⚖️ ANİ OBI KAYMASI TESPİT EDİLDİ");
        assert!(shift.kind.detail_primary().contains("+0.45"));
        assert!(shift.kind.detail_primary().contains("-0.64"));
    }

    #[test]
    fn test_market_sweep_detected_on_multi_level_aggressive_trades() {
        let mut detector = AnomalyDetector::new(50);
        let threshold_usd = 100_000.0;

        // 3 farklı kademede art arda gelen agresif piyasa alışları (is_buyer_maker = false)
        // Kademe 1: 68,000.0'de 1.0 BTC (~$68,000)
        assert!(detector
            .on_trade(68_000.0, 1.0, false, 0.0, threshold_usd, 1_000, "01:00:00.000")
            .is_none());

        // Kademe 2: 68,010.0'da 0.5 BTC (~$34,000)
        assert!(detector
            .on_trade(68_010.0, 0.5, false, 0.0, threshold_usd, 1_200, "01:00:00.200")
            .is_none());

        // Kademe 3: 68,020.0'de 0.8 BTC (~$54,400) -> Toplam 3 kademe ve $156,400 >= $100k
        let sweep = detector
            .on_trade(68_020.0, 0.8, false, 0.0, threshold_usd, 1_400, "01:00:00.400")
            .expect("Agresif piyasa baskını tespit edilmeli");

        assert_eq!(sweep.kind.headline(), "💥 AGRESİF ALIM BASKINI (SWEEP)");
        assert!(sweep.kind.detail_primary().contains("3 kademe"));
        assert!(sweep.kind.detail_secondary().contains("tahtayı"));
    }

    #[test]
    fn test_statistical_whale_fingerprinting_hft_market_maker() {
        let mut detector = AnomalyDetector::new(50);
        let threshold_usd = 1_000_000.0;

        // Fiyata yapışık, hızlı iptal ve sıfır işlem gören spoof duvarı
        detector.on_depth_changes(
            &[LevelChange {
                side: BookSide::Ask,
                price: 68_405.0,
                previous_qty: 0.0,
                new_qty: 20.0, // ~$1.36M
            }],
            threshold_usd,
            1_000,
            "01:00:00.000",
        );

        let alerts = detector.on_depth_changes(
            &[LevelChange {
                side: BookSide::Ask,
                price: 68_405.0,
                previous_qty: 20.0,
                new_qty: 0.0,
            }],
            threshold_usd,
            1_400, // 400ms içinde çekildi
            "01:00:00.400",
        );

        assert_eq!(alerts.len(), 1);
        let fp = alerts[0].fingerprint.as_ref().expect("Parmak izi hesaplanmalı");
        assert_eq!(fp.signature, WhaleSignatureKind::HftMarketMaker);
        assert!(fp.confidence_pct >= 85, "HFT güven skoru >= %85 olmalı");
        assert!(fp.badge().contains("🤖 HFT Market Maker"));
    }

    #[test]
    fn test_statistical_whale_fingerprinting_layering_spoof() {
        let mut detector = AnomalyDetector::new(50);
        let threshold_usd = 500_000.0;

        // Aynı tarafta (ASK) 2 farklı kademeye eş zamanlı sahte duvar konuyor (Layering)
        detector.on_depth_changes(
            &[
                LevelChange {
                    side: BookSide::Ask,
                    price: 68_450.0,
                    previous_qty: 0.0,
                    new_qty: 15.0,
                },
                LevelChange {
                    side: BookSide::Ask,
                    price: 68_460.0,
                    previous_qty: 0.0,
                    new_qty: 15.0,
                },
            ],
            threshold_usd,
            1_000,
            "01:00:00.000",
        );

        // Kademelerden biri çekiliyor (Layering Spoof)
        let alerts = detector.on_depth_changes(
            &[LevelChange {
                side: BookSide::Ask,
                price: 68_450.0,
                previous_qty: 15.0,
                new_qty: 0.0,
            }],
            threshold_usd,
            1_800,
            "01:00:00.800",
        );

        assert_eq!(alerts.len(), 1);
        let fp = alerts[0].fingerprint.as_ref().expect("Parmak izi hesaplanmalı");
        assert_eq!(fp.signature, WhaleSignatureKind::LayeringSpoof);
        assert!(fp.confidence_pct >= 88, "Katmanlı avcı güven skoru >= %88 olmalı");
        assert!(fp.badge().contains("🎣 Katmanlı Avcı"));
    }

    #[test]
    fn test_statistical_whale_fingerprinting_institutional_twap_iceberg() {
        let mut detector = AnomalyDetector::new(50);
        let threshold_usd = 200_000.0;

        let record = detector
            .on_trade(68_400.0, 30.0, true, 2.0, threshold_usd, 1_500, "01:00:01.500")
            .expect("Iceberg alarmı üretilmeli");

        let fp = record.fingerprint.as_ref().expect("Parmak izi olmalı");
        assert_eq!(fp.signature, WhaleSignatureKind::InstitutionalTwap);
        assert!(fp.confidence_pct >= 80);
        assert!(fp.badge().contains("🐋 Kurumsal TWAP/VWAP"));
    }

    #[test]
    fn test_spot_microstructure_regime_classifier_all_regimes() {
        let mut detector = AnomalyDetector::new(50);
        let mut book = OrderBook::new();

        // 1. Dengeli Piyasa Yapıcılığı (Two-Sided Consolidation)
        let normal_bids = vec![(68_000.0, 10.0), (67_990.0, 10.0), (67_980.0, 10.0)];
        let normal_asks = vec![(68_010.0, 10.0), (68_020.0, 10.0), (68_030.0, 10.0)];
        book.apply_snapshot(1, &normal_bids, &normal_asks);

        for step in 0..6 {
            let state = detector.evaluate_spot_regime(&book, 1_000 + step * 100);
            assert_eq!(state.kind, SpotRegimeKind::TwoSidedConsolidation);
            assert!(state.badge().contains("DENGELİ PİYASA YAPICILIĞI"));
        }

        // 2. Ani Derinlik Çökmesi (Flash Thinning): İlk 10 kademe derinliği medyanın %25 altına (%10'a) düşüyor
        let thin_bids = vec![(68_000.0, 1.0), (67_990.0, 1.0), (67_980.0, 1.0)];
        let thin_asks = vec![(68_010.0, 1.0), (68_020.0, 1.0), (68_030.0, 1.0)];
        book.apply_snapshot(2, &thin_bids, &thin_asks);
        let thin_state = detector.evaluate_spot_regime(&book, 2_000);
        assert!(matches!(
            thin_state.kind,
            SpotRegimeKind::FlashThinning { .. }
        ));
        assert!(thin_state.badge().contains("ANİ DERİNLİK ÇÖKMESİ"));

        // Derinliği normale döndür
        book.apply_snapshot(3, &normal_bids, &normal_asks);

        // 3. Gizli Kurumsal Emilim (Institutional Absorption - Dirençte Satış):
        // Ask kademesinde Iceberg gizli satıcı tespit edildiğinde
        detector.on_trade(68_010.0, 35.0, false, 2.0, 200_000.0, 3_000, "01:00:03.000");
        let abs_state = detector.evaluate_spot_regime(&book, 3_100);
        assert_eq!(
            abs_state.kind,
            SpotRegimeKind::InstitutionalAbsorption { side: Side::Ask }
        );
        assert_eq!(
            abs_state.badge(),
            "[ REJİM: 🛡️ GİZLİ EMİLİM (Dirençte Satış) ]"
        );

        // 4. Likidite Vakumu & Baskın (Vacuum Cascade):
        // 3 kademeyi süpüren agresif alım baskını (Market Sweep)
        detector.on_trade(68_010.0, 1.0, false, 0.0, 100_000.0, 4_000, "01:00:04.000");
        detector.on_trade(68_020.0, 1.0, false, 0.0, 100_000.0, 4_100, "01:00:04.100");
        detector.on_trade(68_030.0, 1.0, false, 0.0, 100_000.0, 4_200, "01:00:04.200");
        let vac_state = detector.evaluate_spot_regime(&book, 4_300);
        assert_eq!(
            vac_state.kind,
            SpotRegimeKind::VacuumCascade { side: Side::Bid }
        );
        assert_eq!(
            vac_state.badge(),
            "[ REJİM: 💥 LİKİDİTE VAKUMU (Alım Baskını) ]"
        );
    }

    #[test]
    fn test_shadow_alpha_engine_fee_and_slippage_penalty_across_horizons() {
        let mut engine = ShadowAlphaEngine::new();

        // 1. Ask Spoof çekilişi -> Long (+1) sinyali ($68,000.00 giriş, spread 1.0 bps -> friction = 5.0 + 2.5 = 7.5 bps)
        let spoof_ask = AnomalyKind::Spoof {
            side: Side::Ask,
            price: 68_000.0,
            pulled_qty: 40.0,
            notional_usd: 2_720_000.0,
            duration_ms: 300,
            fill_rate_pct: 0.0,
        };
        engine.on_anomaly_signal(&spoof_ask, Some(68_000.0), 1.0, 1_000);
        assert_eq!(engine.total_signals, 1);
        assert_eq!(engine.pending_trades.len(), 1);

        // 5s sonra fiyat sadece +4.0 bps yükselirse ($68,027.20):
        // Brüt olarak kârlı (+4.0 bps > 0) olmasına rağmen, 7.5 bps komisyon+kayma cezası sonrası NET ZARAR (-3.5 bps) yazmalı!
        engine.on_price_tick(68_027.20, 6_500);
        assert_eq!(engine.horizon_5s.resolved_count, 1);
        assert_eq!(engine.horizon_5s.gross_wins, 1);
        assert_eq!(engine.horizon_5s.net_wins, 0);
        assert!(engine.horizon_5s.cumulative_net_bps < 0.0);

        // 30s ve 60s vadelerinde fiyat +25.0 bps yükselirse ($68,170.00):
        // Net Alfa = 25.0 - 7.5 = +17.5 bps (> 0) -> Hem brüt hem net kazanç!
        engine.on_price_tick(68_170.0, 62_000);
        assert_eq!(engine.horizon_30s.resolved_count, 1);
        assert_eq!(engine.horizon_30s.net_wins, 1);
        assert!((engine.horizon_30s.avg_net_alpha_bps() - 17.5).abs() < 0.2);
        assert!(engine.horizon_30s.cumulative_net_usd > 17.0);
        assert!(engine.pending_trades.is_empty());
    }

    #[test]
    fn test_confluence_sniper_5_factor_scoring_anti_stop_hunt_and_low_rr_veto() {
        let mut detector = AnomalyDetector::new(50);
        let mut book = OrderBook::new();
        let threshold_usd = 500_000.0;

        // 1. Başlangıç tahtası: 68,000.00 BID kademesinde 30 BTC (~$2.04M) kurumsal destek kalesi,
        // karşı tarafta ise 68,850.00 ASK kademesinde uzak direnç kalesi (Geniş Liquidity Void!)
        book.apply_snapshot(
            1,
            &[(68_005.0, 2.0), (68_000.0, 30.0), (67_990.0, 2.0)],
            &[(68_010.0, 2.0), (68_020.0, 2.0), (68_850.0, 35.0)],
        );
        detector.seed_from_orderbook(&book, threshold_usd, 1_000);

        // Henüz 2 saniye geçmişken ve işlem görmemişken (Sahte Kale / Spoof Yemi Riski):
        // is_verified_armor_wall None dönmeli!
        assert!(detector
            .is_verified_armor_wall(Side::Bid, 68_000.0, 3_000)
            .is_none());

        // 68,000.00 BID kalesi kısmi işlem görüyor (gerçek kurumsal alıcı emilimi) ve 12 saniye hayatta kalıyor (t = 13_000ms)
        detector.on_trade(68_000.0, 1.5, true, 28.5, threshold_usd, 5_000, "12:00:05.000");
        assert_eq!(
            detector.is_verified_armor_wall(Side::Bid, 68_000.0, 13_000),
            Some(12_000)
        );

        // Faktör 1 (+30p): Karşı (ASK) tarafta sahte duvar çekilmesi (Spoof)
        detector.on_depth_changes(
            &[LevelChange {
                side: BookSide::Ask,
                price: 68_050.0,
                previous_qty: 0.0,
                new_qty: 20.0,
            }],
            threshold_usd,
            12_000,
            "12:00:12.000",
        );
        detector.on_depth_changes(
            &[LevelChange {
                side: BookSide::Ask,
                price: 68_050.0,
                previous_qty: 20.0,
                new_qty: 0.0,
            }],
            threshold_usd,
            12_400,
            "12:00:12.400",
        );

        // Faktör 2 (+25p): 60s CVD alıcı oranı >= %65
        book.cvd.on_trade(900_000.0, false, 12_500);
        // Faktör 5 (+10p): Rejim -> Likidite Vakumu (Alım Baskını)
        detector.evaluate_spot_regime(&book, 13_000);

        // Faktör 4 (+15p): Lead-Lag öncü borsa onayı ile 5 faktörün tamamı aktif (30 + 25 + 20 + 15 + 10 = 100/100)
        let plan = detector
            .evaluate_sniper_confluence(&book, true, false, 13_000)
            .expect("A+ Sniper planı üretilmeli");

        assert_eq!(plan.direction, Side::Bid);
        assert_eq!(plan.score, 100);
        assert_eq!(plan.status, SniperPlanStatus::ActiveAPlus);
        assert!(plan.is_a_plus());
        assert!(plan.stop_loss_price < 68_000.0);
        // TP2 karşı direnç kalesinin (68,850.0) 2 tick ($2.00) önünde olmalı (68,848.0)
        assert!((plan.tp2_price - 68_848.0).abs() < 1e-6);
        assert!(plan.net_rr >= 2.0);

        // Şimdi karşı direnç kalesi çok yakına (68,080.00 ASK) konulursa -> Net R:R < 2.0 olacağı için
        // 100/100 skora rağmen otomatik olarak `VetoedLowRr` (`⛔ ÖNÜ KAPALI — GİRME`) olmalı!
        book.apply_snapshot(
            2,
            &[(68_005.0, 2.0), (68_000.0, 30.0), (67_990.0, 2.0)],
            &[(68_010.0, 2.0), (68_080.0, 45.0)],
        );
        let vetoed_plan = detector
            .evaluate_sniper_confluence(&book, true, false, 13_500)
            .expect("Veto edilen plan dönmeli");
        assert_eq!(vetoed_plan.status, SniperPlanStatus::VetoedLowRr);
        assert!(vetoed_plan.is_vetoed());
        assert!(vetoed_plan.net_rr < 2.0);
    }

    #[test]
    fn test_pre_trade_realized_net_rr_gate_calculation() {
        // Ham ödül 60 bps, Ham risk 20 bps, sigma = 4 bps
        // Giriş komisyonu 5 bps, Stop komisyonu 5 bps
        // Beklenen kayma = 4 * 1.5 = 6 bps
        // Net Ödül = 60 - 10 = 50 bps
        // Realize Risk = 20 + 5 + 6 = 31 bps
        // Net R:R = 50 / 31 = 1.6129 (< 2.0 => VETO!)
        let net_rr_vetoed = AnomalyDetector::calculate_realized_net_rr(60.0, 20.0, 4.0, 5.0, 5.0);
        assert!((net_rr_vetoed - (50.0 / 31.0)).abs() < 1e-4);
        assert!(net_rr_vetoed < 2.0);

        // Ham ödül 100 bps, Ham risk 20 bps, sigma = 2 bps
        // Beklenen kayma = 2 * 1.5 = 3 bps
        // Net Ödül = 100 - 10 = 90 bps
        // Realize Risk = 20 + 5 + 3 = 28 bps
        // Net R:R = 90 / 28 = 3.214 (>= 2.0 => GEÇER!)
        let net_rr_pass = AnomalyDetector::calculate_realized_net_rr(100.0, 20.0, 2.0, 5.0, 5.0);
        assert!((net_rr_pass - (90.0 / 28.0)).abs() < 1e-4);
        assert!(net_rr_pass >= 2.0);
    }

    /// Fiyattan başlayarak `step` aralıklı, her biri `notional_usd` büyüklüğünde 10 kademe üretir.
    fn ladder(start: f64, step: f64, notional_usd: f64) -> Vec<PriceLevel> {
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
    fn test_cascade_slippage_multiplier_10_level_waterfall() {
        // Long stop @ 100.00: Bid tahtası 100.00, 99.99, ... 99.91 — her kademe $1,000
        let bids = ladder(100.0, -0.01, 1_000.0);
        let model = CascadeSlippageMultiplier::default();

        // Normal rejim: şelale ilk 3 kademeyi ($3,000) yer, $500'lük emrimiz 4. kademede (99.97) dolar
        let normal = model.simulate_stop_exit(Side::Bid, 100.0, 500.0, &bids);
        assert!((normal.cascade_ahead_usd - 3_000.0).abs() < 1e-6);
        assert!((normal.vwap_price - 99.97).abs() < 1e-9);
        assert!((normal.slippage_bps - 3.0).abs() < 1e-6);
        assert_eq!(normal.levels_consumed, 4);
        assert!(normal.fully_absorbed);

        // Faz 33 VWAP motoru aynı emri ilk kademede kaymasız doldururdu: şelale gerçek kaymayı gösterir
        let naive = crate::recorder::RealizedSlippageEngine::default()
            .calculate_vwap_execution(Side::Bid, 100.0, 500.0, &bids);
        assert!(naive.slippage_bps < 1e-9);

        // Aleyhte baskın (2x şiddet): şelale $6,000 yer, emrimiz 7. kademede (99.94) dolar
        let hostile = model.with_intensity(2.0).simulate_stop_exit(Side::Bid, 100.0, 500.0, &bids);
        assert!((hostile.vwap_price - 99.94).abs() < 1e-9);
        assert!((hostile.slippage_bps - 6.0).abs() < 1e-6);

        // Şelale 10 kademenin tamamını yerse kalan emir son kademenin 15 bps altından cezalı dolar
        let wiped = model.with_intensity(5.0).simulate_stop_exit(Side::Bid, 100.0, 500.0, &bids);
        assert!(!wiped.fully_absorbed);
        assert!((wiped.vwap_price - 99.91 * (1.0 - 0.0015)).abs() < 1e-9);

        // Short stop @ 100.00: Ask tahtası yukarı doğru, simetrik sonuç
        let asks = ladder(100.0, 0.01, 1_000.0);
        let short = model.simulate_stop_exit(Side::Ask, 100.0, 500.0, &asks);
        assert!((short.vwap_price - 100.03).abs() < 1e-9);
        assert!((short.slippage_bps - 3.0).abs() < 1e-6);

        // Boş tahta veya geçersiz girdi: kayma yok
        let empty = model.simulate_stop_exit(Side::Bid, 100.0, 500.0, &[]);
        assert_eq!(empty.slippage_bps, 0.0);
    }

    #[test]
    fn test_cascade_intensity_follows_regime_against_position() {
        let against_long = SpotRegimeKind::VacuumCascade { side: Side::Ask };
        let with_long = SpotRegimeKind::VacuumCascade { side: Side::Bid };
        assert_eq!(CascadeSlippageMultiplier::intensity_for_regime(against_long, Side::Bid), 2.0);
        assert_eq!(CascadeSlippageMultiplier::intensity_for_regime(with_long, Side::Bid), 1.0);
        assert_eq!(
            CascadeSlippageMultiplier::intensity_for_regime(
                SpotRegimeKind::FlashThinning { depth_ratio_pct: 20 },
                Side::Ask
            ),
            1.5
        );
        assert_eq!(
            CascadeSlippageMultiplier::intensity_for_regime(
                SpotRegimeKind::TwoSidedConsolidation,
                Side::Bid
            ),
            1.0
        );
    }

    #[test]
    fn test_estimate_stop_cascade_uses_levels_beyond_stop() {
        let mut book = OrderBook::new();
        // Stop 99.95; stopun üstündeki bidler (100.00, 99.98) şelaleye dahil edilmemeli
        book.apply_snapshot(
            1,
            &[
                (100.00, 50.0),
                (99.98, 50.0),
                (99.95, 10.0),
                (99.94, 10.0),
                (99.93, 10.0),
                (99.92, 10.0),
                (99.91, 10.0),
            ],
            &[(100.02, 10.0)],
        );
        // Stop altı kademeler ~$1,000: şelale ilk 3'ünü yer, $300'lık emir 99.92'de dolar
        let bps = AnomalyDetector::estimate_stop_cascade_slippage_bps(&book, Side::Bid, 99.95, 300.0, 1.0)
            .expect("stop altı derinlik görünür");
        assert!((bps - (99.95 - 99.92) / 99.95 * 10_000.0).abs() < 1e-6);

        // Stop görünür tahtanın dışında: tahmin yok
        assert!(AnomalyDetector::estimate_stop_cascade_slippage_bps(&book, Side::Bid, 90.0, 300.0, 1.0)
            .is_none());
    }

    #[test]
    fn test_funding_drag_amortization_settlement_crossing_and_direction() {
        let now = 1_000_000_000_000u64;
        let hour = 3_600_000u64;
        let mut funding = FundingDragDeduction::default();

        // Veri yokken maliyet sıfır ve veri yok olarak işaretlenir
        let none = funding.assess(Side::Bid, 100.0, 90.0, now);
        assert!(!none.data_available);
        assert_eq!(none.drag_bps, 0.0);

        // Hedef 100 bps, saatlik oynaklık 50 bps → (100/50)² = 4 saat tutma
        assert_eq!(funding.estimate_hold_ms(100.0), 4 * hour);
        // Kısa hedef 15 dk tabanına, çok uzak hedef 24 saat tavanına sıkışır
        assert_eq!(funding.estimate_hold_ms(1.0), hour / 4);
        assert_eq!(funding.estimate_hold_ms(10_000.0), 24 * hour);

        // %0.03 (3 bps) pozitif fonlama, bir sonraki ödeme 1 saat sonra
        funding.update(0.0003, Some(now + hour), now);
        // 4 saat tutma ödeme anını keser → amortize 0.5 yerine en az 1 tam ödeme
        assert!((funding.expected_settlements(now, 4 * hour) - 1.0).abs() < 1e-9);
        // 30 dk tutma ödeme anına varmaz → amortize 1/16
        assert!((funding.expected_settlements(now, hour / 2) - 1.0 / 16.0).abs() < 1e-9);
        // 20 saat tutma: 1 saat sonra + 9 saat sonra + 17 saat sonra = 3 ödeme
        assert!((funding.expected_settlements(now, 20 * hour) - 3.0).abs() < 1e-9);

        // Pozitif fonlamada Long öder: 3 bps × 1 ödeme
        let long = funding.assess(Side::Bid, 100.0, 90.0, now);
        assert!(long.data_available);
        assert!((long.drag_bps - 3.0).abs() < 1e-9);
        assert!((long.profit_erosion_pct - 3.0 / 90.0 * 100.0).abs() < 1e-9);
        assert!(!long.crushes_profit);

        // Pozitif fonlamada Short alır: maliyet yok (alınan fonlama kâr sayılmaz)
        let short = funding.assess(Side::Ask, 100.0, 90.0, now);
        assert_eq!(short.drag_bps, 0.0);

        // Net kâr yalnızca 10 bps iken 3 bps fonlama %30 erozyon → veto
        let thin = funding.assess(Side::Bid, 100.0, 10.0, now);
        assert!(thin.crushes_profit);

        // Geçmişte kalmış ödeme zamanı 8 saatlik aralıkla ileri sarılır (now - 1 sa → now + 7 sa)
        funding.update(0.0003, Some(now - hour), now);
        assert!((funding.expected_settlements(now, 6 * hour) - 0.75).abs() < 1e-9);
        assert!((funding.expected_settlements(now, 8 * hour) - 1.0).abs() < 1e-9);

        // 15 dakikadan eski veri bayat sayılır
        let stale = funding.assess(Side::Bid, 100.0, 90.0, now + 16 * 60 * 1_000);
        assert!(!stale.data_available);

        // Parite değişiminde temizlenir
        funding.clear();
        assert!(funding.fresh_rate(now).is_none());
    }

    #[test]
    fn test_realized_net_rr_with_cascade_and_funding_costs() {
        // Ödül 100, risk 20, stop kayması 6, komisyon 5+5, fonlama 4
        // Net Ödül = 100 - 10 - 4 = 86; Net Risk = 20 + 5 + 6 + 4 = 35
        let rr = AnomalyDetector::calculate_realized_net_rr_with_costs(100.0, 20.0, 6.0, 5.0, 5.0, 4.0);
        assert!((rr - 86.0 / 35.0).abs() < 1e-9);
        // Fonlamasız ve σ kaymalı eski hesapla birebir aynı
        let legacy = AnomalyDetector::calculate_realized_net_rr(100.0, 20.0, 4.0, 5.0, 5.0);
        let new = AnomalyDetector::calculate_realized_net_rr_with_costs(100.0, 20.0, 6.0, 5.0, 5.0, 0.0);
        assert!((legacy - new).abs() < 1e-12);
    }

    #[test]
    fn test_sniper_plan_funding_drag_veto_and_cascade_fields() {
        let mut detector = AnomalyDetector::new(50);
        let mut book = OrderBook::new();
        let threshold_usd = 500_000.0;

        // A+ kurulumu (5 faktörün tamamı aktif)
        book.apply_snapshot(
            1,
            &[(68_005.0, 2.0), (68_000.0, 30.0), (67_990.0, 2.0)],
            &[(68_010.0, 2.0), (68_020.0, 2.0), (68_850.0, 35.0)],
        );
        detector.seed_from_orderbook(&book, threshold_usd, 1_000);
        detector.on_trade(68_000.0, 1.5, true, 28.5, threshold_usd, 5_000, "12:00:05.000");
        for (prev, new, ts) in [(0.0, 20.0, 12_000), (20.0, 0.0, 12_400)] {
            detector.on_depth_changes(
                &[LevelChange {
                    side: BookSide::Ask,
                    price: 68_050.0,
                    previous_qty: prev,
                    new_qty: new,
                }],
                threshold_usd,
                ts,
                "12:00:12.000",
            );
        }
        book.cvd.on_trade(900_000.0, false, 12_500);
        detector.evaluate_spot_regime(&book, 13_000);

        // Fonlama verisi yokken: A+ ve fonlama maliyeti sıfır
        let base = detector
            .evaluate_sniper_confluence(&book, true, false, 13_000)
            .expect("A+ plan");
        assert_eq!(base.status, SniperPlanStatus::ActiveAPlus);
        assert_eq!(base.funding_drag_bps, 0.0);
        assert!(base.expected_hold_ms > 0);
        assert!(base.expected_stop_slippage_bps >= base.sigma_micro_bps * 1.5);

        // Ilımlı fonlama (%0.01): plan A+ kalır ama net R:R düşer
        detector.funding_drag.update(0.0001, Some(13_000 + 3_600_000), 13_000);
        let mild = detector
            .evaluate_sniper_confluence(&book, true, false, 13_000)
            .expect("plan");
        assert_eq!(mild.status, SniperPlanStatus::ActiveAPlus);
        assert!(mild.funding_drag_bps > 0.0);
        assert!(mild.net_rr < base.net_rr);

        // Aşırı fonlama (%0.30 / 8 sa): net kârın %20'sinden fazlası → fonlama vetosu
        detector.funding_drag.update(0.003, Some(13_000 + 3_600_000), 13_000);
        let vetoed = detector
            .evaluate_sniper_confluence(&book, true, false, 13_000)
            .expect("veto edilen plan");
        assert_eq!(vetoed.status, SniperPlanStatus::VetoedFundingDrag);
        assert!(vetoed.is_vetoed());
        assert!(!vetoed.is_a_plus());

        // Parite değişimi fonlama verisini siler
        detector.reset_all();
        assert!(detector.funding_drag.fresh_rate(13_000).is_none());
    }

    #[test]
    fn test_kelly_vault_3x_leverage_cap_fee_erosion_anti_martingale_and_circuit_breaker() {
        let mut vault = KellyCompoundingVault::new(100.0);

        // 1. 60 Günde 2x (+1.16%/gün) hedef yörüngesi doğrulaması:
        let day60_target = vault.target_equity_for_day(60);
        assert!(
            (day60_target - 199.7).abs() < 2.0,
            "60. gün bileşik hedefi ~$200 olmalı, hesaplanan: {day60_target}"
        );

        // 2. Dar Stop (%0.15 = 15 bps) Tuzak Testi:
        // Klasik formül $1.60 / 0.0015 = $1,066.67 (10.6x kaldıraç) açmak ister,
        // ancak Sert Kaldıraç Tavanı (Max 3x) pozisyonu $300.00 ile sınırlandırmalı!
        // Ayrıca 15 bps stop * 2.0 R:R = 30 bps brüt kâr ($0.90) içinde ~12 bps komisyon ($0.36)
        // %40 erozyon (> %20) yarattığı için Taker reddedilip Maker Post-Only önerilmeli!
        let tight_alloc = vault.evaluate_position_sizing(15.0, 2.0, 68_000.0, true, 2.0);
        assert!((tight_alloc.risk_pct - 1.6).abs() < 1e-6);
        assert!(tight_alloc.leverage_clamped);
        assert!((tight_alloc.position_size_usd - 300.0).abs() < 1e-6);
        assert!((tight_alloc.effective_leverage - 3.0).abs() < 1e-6);
        assert!(tight_alloc.fee_erosion_pct > 20.0);
        assert!(matches!(
            tight_alloc.execution_mode,
            OrderExecutionMode::MakerPostOnly { .. }
        ));
        assert!(tight_alloc
            .execution_mode
            .label_tr()
            .contains("MAKER (POST-ONLY) LİMİT EMİR KULLAN"));

        // 3. Geniş Stop (40 bps) ve Yüksek R:R (2.5) Testi -> Komisyon erozyonu <= %20, Taker uygun!
        let wide_alloc = vault.evaluate_position_sizing(40.0, 2.5, 68_000.0, true, 1.0);
        assert!(wide_alloc.fee_erosion_pct <= 20.0);
        assert_eq!(wide_alloc.execution_mode, OrderExecutionMode::TakerAllowed);

        // 4. Anti-Martingale Dinamik Risk Kısıcı (Drawdown Throttling):
        // Üst üste 2 stop yenildiğinde işlem başı risk %1.6'dan otomatik olarak %0.8'e (yarıya) düşmeli!
        vault.record_trade_outcome(-0.40);
        assert!(!vault.is_drawdown_throttled());
        assert!((vault.active_risk_pct() - 1.6).abs() < 1e-6);
        vault.record_trade_outcome(-0.40);
        assert!(vault.is_drawdown_throttled());
        assert!((vault.active_risk_pct() - 0.8).abs() < 1e-6);

        // Net kârlı bir işlem geldiğinde tekrar %1.6 normal riske dönmeli!
        vault.record_trade_outcome(2.00);
        assert!(!vault.is_drawdown_throttled());
        assert!((vault.active_risk_pct() - 1.6).abs() < 1e-6);

        // 5. Günlük +1.16% 2x Bileşik Hedef Tamamlandı durumu:
        vault.record_trade_outcome(1.50); // Günlük net: +$2.70 (+2.70% >= +1.16%)
        assert_eq!(vault.daily_state(), VaultDailyState::CompoundTargetReached);
        assert!(vault
            .daily_state()
            .badge_tr()
            .contains("GÜNLÜK 2X BİLEŞİK HEDEF TAMAMLANDI"));

        // 6. Faz 34.1: Günlük -%2.5 Zarar Kesici Şalter (Circuit Breaker):
        vault.record_trade_outcome(-6.00); // Günlük net: -$3.30 (-3.30% <= -2.5%)
        assert_eq!(vault.daily_state(), VaultDailyState::CircuitBreakerLocked);
        assert!(vault.is_circuit_breaker_triggered());
        assert!(vault.circuit_breaker_reason_tr().unwrap().contains("-%2.5"));
        let locked_alloc = vault.evaluate_position_sizing(25.0, 2.5, 68_000.0, true, 1.0);
        assert!((locked_alloc.position_size_usd - 0.0).abs() < 1e-6);
    }

    #[test]
    fn test_monte_carlo_streak_scaling_and_consecutive_losses_circuit_breaker() {
        let mut vault = KellyCompoundingVault::new(100.0);

        // 1. Zirveden her %1 çekilmede %50 risk küçültme (Streak Scaling)
        assert!((vault.drawdown_from_hwm_pct() - 0.0).abs() < 1e-6);
        assert!((vault.streak_scaling_multiplier() - 1.0).abs() < 1e-6);
        assert!((vault.active_risk_pct() - 1.6).abs() < 1e-6);

        // Kasa -$1.20 zarar gördü: HWM $100 -> Güncel $98.80 (Çekilme: %1.20 >= %1.0)
        // Risk: 1.6 * 0.5 = %0.80
        vault.record_trade_outcome(-1.20);
        assert!((vault.drawdown_from_hwm_pct() - 1.20).abs() < 1e-4);
        assert!((vault.streak_scaling_multiplier() - 0.50).abs() < 1e-4);
        assert!((vault.active_risk_pct() - 0.80).abs() < 1e-4);

        // Kasa -$0.90 daha zarar gördü: Toplam $97.90 (Çekilme: %2.10 >= %2.0)
        // Risk: 1.6 * 0.25 = %0.40
        vault.record_trade_outcome(-0.90);
        assert!((vault.drawdown_from_hwm_pct() - 2.10).abs() < 1e-4);
        assert!((vault.streak_scaling_multiplier() - 0.25).abs() < 1e-4);
        assert!((vault.active_risk_pct() - 0.40).abs() < 1e-4);

        // 2. Faz 34.1: Üst üste 3 stopta Revenge Kalkanı kilidi (Günlük zarar < %2.5 olsa bile!)
        let mut tilt_vault = KellyCompoundingVault::new(100.0);
        tilt_vault.record_trade_outcome(-0.40); // 1. stop (net -$0.40)
        assert_eq!(tilt_vault.daily_state(), VaultDailyState::ActiveTrading);
        tilt_vault.record_trade_outcome(-0.40); // 2. stop (net -$0.80)
        assert_eq!(tilt_vault.daily_state(), VaultDailyState::ActiveTrading);
        tilt_vault.record_trade_outcome(-0.40); // 3. stop (net -$1.20 = -%1.2 < -%2.5 ama 3 ardışık stop!)
        assert_eq!(tilt_vault.consecutive_losses, 3);
        assert!(tilt_vault.is_circuit_breaker_triggered());
        assert_eq!(tilt_vault.daily_state(), VaultDailyState::CircuitBreakerLocked);
        assert_eq!(
            tilt_vault.circuit_breaker_reason_tr(),
            Some("Revenge Trading Kalkanı (Üst Üste 3 Stop)")
        );

        // 3. Faz 34.1: Günlük -%2.5 sert zarar şalteri kilidi (Tek işlemde aşılsa bile)
        let mut hard_dd_vault = KellyCompoundingVault::new(100.0);
        hard_dd_vault.record_trade_outcome(-2.60); // Günlük -%2.60 <= -%2.5
        assert_eq!(hard_dd_vault.consecutive_losses, 1);
        assert!(hard_dd_vault.is_circuit_breaker_triggered());
        assert_eq!(hard_dd_vault.daily_state(), VaultDailyState::CircuitBreakerLocked);
        assert_eq!(
            hard_dd_vault.circuit_breaker_reason_tr(),
            Some("Günlük Sert Zarar Şalteri (-%2.5 Net Zarar)")
        );
    }

    /// 1 Hz tik akışı yardımcısı: `[from_s, to_s)` aralığında her saniye bir rejim tiki gönderir.
    /// Kilidin açıldığı saniyeyi döndürür.
    fn feed_regime_ticks(
        vault: &mut KellyCompoundingVault,
        from_s: u64,
        to_s: u64,
        sigma_bps: f64,
        regime: SpotRegimeKind,
    ) -> Option<u64> {
        let mut unlocked_at = None;
        for s in from_s..to_s {
            if vault.on_regime_tick(sigma_bps, regime, s * 1_000) && unlocked_at.is_none() {
                unlocked_at = Some(s);
            }
        }
        unlocked_at
    }

    #[test]
    fn test_regime_decay_auto_unlock_cooldown_volatility_consolidation_and_daily_quota() {
        let mut vault = KellyCompoundingVault::new(100.0);
        let calm = SpotRegimeKind::TwoSidedConsolidation;
        let storm = SpotRegimeKind::VacuumCascade { side: Side::Ask };

        // 1. 30 dk sakin piyasa: tarihsel medyan ~5 bps, kasa kilitsiz
        assert_eq!(feed_regime_ticks(&mut vault, 0, 1_800, 5.0, calm), None);
        assert_eq!(vault.regime_unlock.status(), RegimeUnlockStatus::NotLocked);
        assert!((vault.regime_unlock.median_volatility_bps().unwrap() - 5.0).abs() < 1e-9);

        // 2. Üst üste 3 stop -> kilit
        for _ in 0..3 {
            vault.record_trade_outcome(-0.30);
        }
        assert_eq!(vault.daily_state(), VaultDailyState::CircuitBreakerLocked);

        // 3. Kilitten sonra 10 dk fırtına: soğuma süresinde, kilit açılmaz
        assert_eq!(feed_regime_ticks(&mut vault, 1_800, 2_400, 15.0, storm), None);
        assert!(matches!(
            vault.regime_unlock.status(),
            RegimeUnlockStatus::CoolingDown { .. }
        ));
        assert_eq!(vault.regime_unlock.locked_since_ms(), Some(1_800_000));

        // 4. Piyasa sakinleşir: volatilite medyana döner, rejim dengeli. Piyasa 5 dk'dan uzun
        //    süredir sakin olsa bile 30 dk soğuma (1_800s + 1_800s = 3_600s) dolmadan açılmaz.
        let unlocked_at = feed_regime_ticks(&mut vault, 2_400, 4_000, 5.0, calm);
        assert_eq!(unlocked_at, Some(3_600));
        assert_eq!(vault.regime_unlock.status(), RegimeUnlockStatus::NotLocked);
        assert!(vault.take_unlock_notice());
        assert!(!vault.take_unlock_notice(), "Bildirim yalnızca bir kez verilmeli");

        // 5. Deneme modu: stop serisi sıfır, yeni oturum bazı, risk yarıya iner, limitler sıkılaşır
        assert_eq!(vault.daily_state(), VaultDailyState::ActiveTrading);
        assert!(vault.probation_active);
        assert_eq!(vault.consecutive_losses, 0);
        assert!((vault.session_start_equity_usd - vault.current_equity_usd).abs() < 1e-9);
        assert!((vault.effective_loss_limit_pct() - 1.25).abs() < 1e-9);
        assert_eq!(vault.effective_max_consecutive_losses(), 2);
        assert!(vault.effective_risk_pct() <= vault.active_risk_pct() * 0.5 + 1e-9);
        assert_eq!(vault.regime_unlock.auto_unlocks_today, 1);

        // 6. Deneme modunda 2 stop -> yeniden kilit; günlük hak kullanıldığı için bir daha açılmaz
        vault.record_trade_outcome(-0.20);
        vault.record_trade_outcome(-0.20);
        assert_eq!(vault.daily_state(), VaultDailyState::CircuitBreakerLocked);
        assert!(vault
            .circuit_breaker_reason_tr()
            .unwrap()
            .contains("Deneme Modu Şalteri"));
        assert_eq!(feed_regime_ticks(&mut vault, 4_000, 9_000, 5.0, calm), None);
        assert_eq!(
            vault.regime_unlock.status(),
            RegimeUnlockStatus::DailyUnlockQuotaUsed
        );

        // 7. Yeni gün: kilit, deneme modu ve otomatik açma hakkı sıfırlanır
        vault.start_new_day(2);
        assert_eq!(vault.daily_state(), VaultDailyState::ActiveTrading);
        assert!(!vault.probation_active);
        assert_eq!(vault.regime_unlock.auto_unlocks_today, 0);
        assert_eq!(vault.active_day, 2);
    }

    #[test]
    fn test_regime_decay_auto_unlock_blocked_by_elevated_volatility_and_unstable_regime() {
        let calm = SpotRegimeKind::TwoSidedConsolidation;

        // Volatilite medyanın %5'inden fazla üstünde kaldıkça soğuma bitse de kilit açılmaz
        let mut vault = KellyCompoundingVault::new(100.0);
        feed_regime_ticks(&mut vault, 0, 1_800, 5.0, calm);
        vault.record_trade_outcome(-2.60);
        assert_eq!(vault.daily_state(), VaultDailyState::CircuitBreakerLocked);
        assert_eq!(feed_regime_ticks(&mut vault, 1_800, 5_400, 9.0, calm), None);
        assert!(matches!(
            vault.regime_unlock.status(),
            RegimeUnlockStatus::VolatilityElevated { .. }
        ));

        // Volatilite normal ama rejim dengeli değil (Ani Derinlik Çökmesi) -> açılmaz
        let mut thin_vault = KellyCompoundingVault::new(100.0);
        feed_regime_ticks(&mut thin_vault, 0, 1_800, 5.0, calm);
        thin_vault.record_trade_outcome(-2.60);
        let thin = SpotRegimeKind::FlashThinning { depth_ratio_pct: 20 };
        assert_eq!(feed_regime_ticks(&mut thin_vault, 1_800, 5_400, 5.0, thin), None);

        // Dengeli rejim 5 dk sürmeden bozulursa sayaç sıfırlanır
        assert_eq!(feed_regime_ticks(&mut thin_vault, 5_400, 5_640, 5.0, calm), None);
        assert!(matches!(
            thin_vault.regime_unlock.status(),
            RegimeUnlockStatus::AwaitingConsolidation { .. }
        ));
        assert_eq!(feed_regime_ticks(&mut thin_vault, 5_640, 5_650, 5.0, thin), None);
        assert_eq!(feed_regime_ticks(&mut thin_vault, 5_650, 5_940, 5.0, calm), None);
        assert_eq!(
            feed_regime_ticks(&mut thin_vault, 5_940, 6_000, 5.0, calm),
            Some(5_950)
        );

        // Isınmamış geçmişle (2 dk'dan az örnek) kilit açılmaz
        let mut cold_vault = KellyCompoundingVault::new(100.0);
        cold_vault.record_trade_outcome(-2.60);
        cold_vault.regime_unlock.min_cooldown_ms = 0;
        assert_eq!(feed_regime_ticks(&mut cold_vault, 0, 60, 5.0, calm), None);
        assert!(matches!(
            cold_vault.regime_unlock.status(),
            RegimeUnlockStatus::WarmingUp { .. }
        ));
    }

    #[test]
    fn test_true_compounding_sizer_scales_with_equity_and_never_martingales() {
        let sizer = TrueCompoundingSizer::default();

        // 1. Gün 1, $100: yörüngede; 2x için gereken günlük oran 2^(1/60) - 1 = %1.162
        let start = sizer.snapshot(100.0, 100.0, 1, 60, 1.16);
        assert_eq!(start.pace, CompoundingPace::OnTrack);
        assert_eq!(start.remaining_days, 60);
        assert!((start.target_equity_usd - 200.0).abs() < 1e-9);
        assert!((start.required_daily_rate_pct - 1.1619).abs() < 1e-3);
        assert!((start.pace_risk_multiplier - 1.0).abs() < 1e-9);

        // 2. Yörüngenin üstünde: kazanç korunur (x0.75)
        let ahead = sizer.snapshot(100.0, 105.0, 1, 60, 1.16);
        assert_eq!(ahead.pace, CompoundingPace::AheadOfCurve);
        assert!((ahead.pace_risk_multiplier - 0.75).abs() < 1e-9);

        // 3. Yörüngenin altında: gereken oran artar ama risk ASLA artırılmaz
        let behind = sizer.snapshot(100.0, 95.0, 10, 60, 1.16);
        assert_eq!(behind.pace, CompoundingPace::BehindCurve);
        assert!((behind.pace_risk_multiplier - 1.0).abs() < 1e-9);
        assert!(behind.required_daily_rate_pct > start.required_daily_rate_pct);
        assert_eq!(behind.remaining_days, 51);

        // 4. 2x hedefi tamamlandı: risk yarıya iner, gereken oran sıfır
        let done = sizer.snapshot(100.0, 201.0, 40, 60, 1.16);
        assert_eq!(done.pace, CompoundingPace::TargetReached);
        assert!((done.pace_risk_multiplier - 0.5).abs() < 1e-9);
        assert!(done.required_daily_rate_pct.abs() < 1e-9);

        // 5. Risk bütçesi sabit dolar değil, güncel kasayla bileşik büyür:
        //    Gün 31'de yörüngedeki kasa (~$141) aynı stop için ~1.41x risk bütçesi alır.
        let day1 = KellyCompoundingVault::new(100.0);
        let mut day31 = KellyCompoundingVault::new(100.0);
        day31.current_equity_usd = day31.target_equity_for_day(30);
        day31.high_water_mark_usd = day31.current_equity_usd;
        day31.start_new_day(31);
        let a = day1.evaluate_position_sizing(80.0, 2.5, 68_000.0, true, 1.0);
        let b = day31.evaluate_position_sizing(80.0, 2.5, 68_000.0, true, 1.0);
        assert_eq!(b.compounding_pace, CompoundingPace::OnTrack);
        let growth = day31.current_equity_usd / 100.0;
        assert!((b.risk_budget_usd / a.risk_budget_usd - growth).abs() < 1e-6);
        assert!((b.position_size_usd / a.position_size_usd - growth).abs() < 1e-6);

        // 6. Küçük kasa + derin çekilme + geniş stop: $10 minimum emrin altında kalır,
        //    sabit tabanla şişirilmez; işaretlenir.
        let mut tiny = KellyCompoundingVault::new(10.0);
        tiny.record_trade_outcome(-0.5); // %5 çekilme -> risk %0.2 tabanına iner
        tiny.start_new_day(2); // günlük şalteri temizle, HWM çekilmesi kalsın
        let tiny_alloc = tiny.evaluate_position_sizing(500.0, 2.5, 68_000.0, true, 1.0);
        assert!(tiny_alloc.position_size_usd < 10.0);
        assert!(tiny_alloc.below_min_notional);
        assert!(!a.below_min_notional);
    }

    #[test]
    fn test_three_stage_sweep_absorption_micro_bos_and_vwap_magnet_reversal() {
        let mut detector = AnomalyDetector::new(50);
        let mut book = OrderBook::new();
        book.apply_snapshot(
            1,
            &[(67_900.0, 10.0), (67_850.0, 10.0)],
            &[(68_000.0, 10.0), (68_050.0, 10.0)],
        );

        // 1. Önce VWAP ve Seans Tepe/Dip havuzunu ısıt (>= 8 örneklem, >= 15s süre):
        // Seans aralığı: 67,980.00 (Session Low) .. 68,020.00 (Session High), VWAP ~ 68,000.00 (σ ~ $20)
        for i in 0..8 {
            let p = if i % 2 == 0 { 68_020.0 } else { 67_980.0 };
            book.session_vwap.on_trade(p, 2.0, 1_000 + (i as u64) * 2_500);
        }
        assert!(book.session_vwap.is_warmed_up(20_000));

        // 2. AŞAMA 1 (Stage1LiquiditySweep):
        // Fiyat 67,980.00 seans dibini ve -2σ bandını delerek 67,850.00'ye iğne atıyor!
        // KRİTİK KURAL: Tek iğnede ASLA erken giriş sinyali üretilmemeli ("düşen bıçağı tutma")!
        book.session_vwap.on_trade(67_850.0, 2.0, 21_000);
        let stage1 = detector.evaluate_sweep_reclaim(&book, 67_850.0, true, 21_000);
        assert!(matches!(
            stage1,
            SweepReclaimStage::Stage1LiquiditySweep {
                direction: Side::Bid,
                swept_level: 67_980.0,
                outside_2sigma: true,
                ..
            }
        ));
        assert!(!stage1.is_entry_confirmed());
        assert!(stage1
            .badge()
            .unwrap()
            .contains("LİKİDİTE AVI (1/3): ⚠️ Seans Dibi ($67980.00) Süpürüldü"));

        // 3. AŞAMA 2 (Stage2InstitutionalAbsorption):
        // Kırılım noktasında (67,850.00 BID) Iceberg kurumsal alıcı satış baskısını emiyor!
        // Ancak fiyat henüz 67,980.00 üstüne geri dönmediği için hala erken giriş verilmemeli!
        detector.on_trade(67_850.0, 25.0, true, 2.0, 200_000.0, 22_000, "12:00:22.000");
        let stage2 = detector.evaluate_sweep_reclaim(&book, 67_855.0, true, 22_100);
        assert!(matches!(
            stage2,
            SweepReclaimStage::Stage2InstitutionalAbsorption {
                direction: Side::Bid,
                swept_level: 67_980.0,
                outside_2sigma: true,
                ..
            }
        ));
        assert!(!stage2.is_entry_confirmed());
        assert!(stage2.badge().unwrap().contains("LİKİDİTE AVI (2/3)"));

        // 4. AŞAMA 3 (Stage3MicroBosReclaim):
        // Fiyat süpürülen 67,980.00 seviyesinin içine agresif alımla (is_buyer_maker = false) geri dönüyor (67,990.00)!
        // Artık 3 aşama tamamlandı ve -2σ dışından döndüğü için `🧲 VWAP MIKNATIS DÖNÜŞÜ` onaylanmalı!
        book.session_vwap.on_trade(67_990.0, 4.0, 23_000);
        let stage3 = detector.evaluate_sweep_reclaim(&book, 67_990.0, false, 23_000);
        assert!(matches!(
            stage3,
            SweepReclaimStage::Stage3MicroBosReclaim {
                direction: Side::Bid,
                swept_level: 67_980.0,
                reclaim_price: 67_990.0,
                is_vwap_magnet: true,
                ..
            }
        ));
        assert!(stage3.is_entry_confirmed());
        assert!(stage3
            .badge()
            .unwrap()
            .contains("VWAP MIKNATIS DÖNÜŞÜ (3/3 ONAYLI LONG)"));
    }
}
