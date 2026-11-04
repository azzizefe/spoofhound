use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use crate::{
    config::Exchange,
    detector::{Side, SpotRegimeKind},
    orderbook::{LeadLagRadar, LiquidityClusters, OrderBook},
};

/// Faz 27: Kırılım vs Likidite Tuzağı Sınıflandırması.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TjrBreakoutClassification {
    /// Gerçek Kırılım: Agresif akış + OBI + CVD onayı ile trend devamı (Tuzak yok, trend yönünde devam).
    RealBreakout,
    /// Likidite Avı Tuzağı: Seviye delindi ancak CVD absorpsiyonu / Iceberg / OBI dönüşü kanıtlandı -> TJR Dönüş Kurulumu!
    LiquiditySweepTrap,
    /// Rejim Koruması Tarafından Veto Edildi: Aşırı volatilite veya Vakum Kaskadı (Trend önüne atlanmaz).
    VetoedByRegime,
    /// Nötr / Yetersiz Konfluens: Kırılım veya sweep net olarak teyit edilemedi.
    Indeterminate,
    /// Faz 32.1: En az 2 büyük borsada aynı seviye delinmedi; lokal borsa gürültüsü / arbitraj tuzağı vetosu
    LocalVenueNoiseVeto,
    /// Faz 32.2: Lider borsada kurumsal momentum sweep yönünde akıyor; önüne atlama vetosu
    LeaderImpulseVeto,
}

impl TjrBreakoutClassification {
    pub fn label_tr(&self) -> &'static str {
        match self {
            TjrBreakoutClassification::RealBreakout => "🚀 GERÇEK KIRILIM (Trend Devamı)",
            TjrBreakoutClassification::LiquiditySweepTrap => "🎯 LİKİDİTE AVI TUZAĞI (TJR Dönüş Kurulumu)",
            TjrBreakoutClassification::VetoedByRegime => "⚠️ REJİM VETOSU (Trend Şelalesi / Aşırı Volatilite)",
            TjrBreakoutClassification::Indeterminate => "⏳ BELİRSİZ (Konfluens Bekleniyor)",
            TjrBreakoutClassification::LocalVenueNoiseVeto => {
                "🔇 LOKAL BORSA GÜRÜLTÜSÜ (Çapraz Borsa Teyitsiz Fitil Vetosu)"
            }
            TjrBreakoutClassification::LeaderImpulseVeto => {
                "👑 LİDER BORSA MOMENTUM VETOSU (Kurumsal Akışın Önüne Atlama Vetosu)"
            }
        }
    }
}

/// Faz 27: TJR Dönüş / Kırılım Kurulum Sinyali.
#[derive(Debug, Clone, PartialEq)]
pub struct TjrSetupSignal {
    /// Önerilen reaksiyon yönü (Örn: EQH sweep trap -> `Side::Ask` tarafında short / satış)
    pub direction: Side,
    /// Süpürülen likidite seviyesi türü
    pub swept_kind: LiquidityLevelKind,
    /// Kırılım / Sweep sınıflandırması
    pub classification: TjrBreakoutClassification,
    /// İstatistiksel Güven Skoru (`0..=100`)
    pub confidence_score: u8,
    /// Süpürülen merkez fiyat
    pub swept_price: f64,
    /// Emilim hacmi ($USD$)
    pub absorption_usd: f64,
    /// Anlık Emir Defteri Dengesizliği (OBI)
    pub obi: f64,
    /// Son 60s Alıcı / Satıcı CVD Oranı (`(buyer_pct, seller_pct)`)
    pub cvd_ratio: (f64, f64),
    /// Zaman damgası (ms)
    pub timestamp_ms: u64,
    /// Detaylı tetiklenme sebebi
    pub reason: String,
}

impl TjrSetupSignal {
    /// Faz 27.2: İstatistiksel Güven Skorunu (`0..=100`) hesaplar:
    /// - Emilim hacmi tutarı ($USD$) (max 35p):
    ///   - >= $500k: 35p, >= $200k: 25p, >= $50k: 15p, aksi halde 5p
    /// - Karşıt Emir Defteri Dengesizliği (OBI) (max 30p):
    ///   - Beklenen dönüş yönünde OBI > 0.40 ise +30p, > 0.15 ise +20p, > 0.0 ise +10p
    /// - Gizli Emir / Iceberg Emilim Kanıtı (max 20p):
    ///   - Iceberg aktifse +20p
    /// - Mikro Yapı Rejimi Uyumu (max 15p):
    ///   - İki taraflı konsolidasyon veya kurumsal emilim rejimi: +15p
    pub fn compute_confidence_score(
        absorption_usd: f64,
        favorable_obi: f64,
        has_iceberg: bool,
        regime: SpotRegimeKind,
    ) -> u8 {
        let mut score: u8 = 0;

        // 1. Emilim Hacmi (max 35p)
        if absorption_usd >= 500_000.0 {
            score = score.saturating_add(35);
        } else if absorption_usd >= 200_000.0 {
            score = score.saturating_add(25);
        } else if absorption_usd >= 50_000.0 {
            score = score.saturating_add(15);
        } else if absorption_usd > 0.0 {
            score = score.saturating_add(5);
        }

        // 2. Karşıt OBI Dengesizliği (max 30p)
        if favorable_obi >= 0.40 {
            score = score.saturating_add(30);
        } else if favorable_obi >= 0.15 {
            score = score.saturating_add(20);
        } else if favorable_obi > 0.0 {
            score = score.saturating_add(10);
        }

        // 3. Iceberg / Gizli Emilim (max 20p)
        if has_iceberg {
            score = score.saturating_add(20);
        }

        // 4. Rejim Uyumu (max 15p)
        match regime {
            SpotRegimeKind::TwoSidedConsolidation => score = score.saturating_add(15),
            SpotRegimeKind::InstitutionalAbsorption { .. } => score = score.saturating_add(15),
            SpotRegimeKind::FlashThinning { .. } => score = score.saturating_add(5),
            SpotRegimeKind::VacuumCascade { .. } => {}
        }

        score.min(100)
    }
}

/// Faz 26: SMC / TJR Likidite Seviyesi Türü.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LiquidityLevelKind {
    /// Eşit Tepeler (Equal Highs - Alıcı Stopları / Buy-Side Liquidity)
    EqualHighs,
    /// Eşit Dipler (Equal Lows - Satıcı Stopları / Sell-Side Liquidity)
    EqualLows,
    /// Dünün En Yükseği (Previous Day High - PDH)
    PreviousDayHigh,
    /// Dünün En Düşüğü (Previous Day Low - PDL)
    PreviousDayLow,
    /// Seansın En Yükseği (Session High)
    SessionHigh,
    /// Seansın En Düşüğü (Session Low)
    SessionLow,
    /// L2 Defterindeki Kurumsal Destek Kalesi
    FortressSupport,
    /// L2 Defterindeki Kurumsal Direnç Kalesi
    FortressResistance,
}

impl LiquidityLevelKind {
    pub fn label_tr(&self) -> &'static str {
        match self {
            LiquidityLevelKind::EqualHighs => "EQH (Alıcı Stop Havuzu)",
            LiquidityLevelKind::EqualLows => "EQL (Satıcı Stop Havuzu)",
            LiquidityLevelKind::PreviousDayHigh => "PDH (Dünün Zirvesi)",
            LiquidityLevelKind::PreviousDayLow => "PDL (Dünün Dibi)",
            LiquidityLevelKind::SessionHigh => "Seans Zirvesi (Session High)",
            LiquidityLevelKind::SessionLow => "Seans Dibi (Session Low)",
            LiquidityLevelKind::FortressSupport => "🛡️ Kurumsal Destek Kalesi",
            LiquidityLevelKind::FortressResistance => "⚔️ Kurumsal Direnç Kalesi",
        }
    }

    /// Seviyenin hangi yönlü stop/likidite avı oluşturduğunu döndürür:
    /// - `Side::Ask`: Tepe seviyeleri veya Direnç Kalesi (Alıcı stopları / Yukarı sweep)
    /// - `Side::Bid`: Dip seviyeleri veya Destek Kalesi (Satıcı stopları / Aşağı sweep)
    pub fn side(&self) -> Side {
        match self {
            LiquidityLevelKind::EqualHighs
            | LiquidityLevelKind::PreviousDayHigh
            | LiquidityLevelKind::SessionHigh
            | LiquidityLevelKind::FortressResistance => Side::Ask,
            LiquidityLevelKind::EqualLows
            | LiquidityLevelKind::PreviousDayLow
            | LiquidityLevelKind::SessionLow
            | LiquidityLevelKind::FortressSupport => Side::Bid,
        }
    }
}

/// Faz 26: Borsalar arası fitil ve spread gürültüsünü süzen $\pm 10\text{ bps}$ toleranslı
/// Dinamik Likidite Yoğunluk Bandı (Liquidity Cluster Band).
#[derive(Debug, Clone, PartialEq)]
pub struct LiquidityClusterBand {
    pub center_price: f64,
    pub min_price: f64,
    pub max_price: f64,
    pub tolerance_bps: f64,
    pub total_notional_usd: f64,
    pub touch_count: u32,
    pub kind: LiquidityLevelKind,
    pub is_swept: bool,
    pub swept_at_ms: Option<u64>,
}

impl LiquidityClusterBand {
    /// Yeni bir likidite yoğunluk bandı oluşturur ($\pm \text{tolerance\_bps}$, varsayılan $10\text{ bps}$).
    pub fn new(center_price: f64, tolerance_bps: f64, notional_usd: f64, kind: LiquidityLevelKind) -> Self {
        let tol = tolerance_bps.clamp(2.0, 30.0);
        let delta = center_price * (tol / 10_000.0);
        Self {
            center_price,
            min_price: (center_price - delta).max(0.0),
            max_price: center_price + delta,
            tolerance_bps: tol,
            total_notional_usd: notional_usd.max(0.0),
            touch_count: 1,
            kind,
            is_swept: false,
            swept_at_ms: None,
        }
    }

    /// Verilen fiyatın bu likidite bandının içinde olup olmadığını kontrol eder.
    pub fn contains_price(&self, price: f64) -> bool {
        price >= self.min_price && price <= self.max_price
    }

    /// Fiyat seviyeyi delip geçti mi (Sweep gerçekleşti mi)?
    /// - Alıcı Stopları (EQH/PDH): Fiyat `max_price` üstüne çıktıysa sweep!
    /// - Satıcı Stopları (EQL/PDL): Fiyat `min_price` altına indiyse sweep!
    pub fn evaluate_sweep(&mut self, trade_price: f64, now_ms: u64) -> bool {
        if self.is_swept {
            return false;
        }

        let is_breached = match self.kind.side() {
            Side::Ask => trade_price >= self.max_price,
            Side::Bid => trade_price <= self.min_price,
        };

        if is_breached {
            self.is_swept = true;
            self.swept_at_ms = Some(now_ms);
            true
        } else {
            false
        }
    }

    /// Bandın merkez fiyata olan uzaklığını baz puan (`bps`) cinsinden hesaplar.
    pub fn distance_bps(&self, current_price: f64) -> f64 {
        if current_price <= 0.0 {
            return 0.0;
        }
        ((self.center_price - current_price).abs() / current_price) * 10_000.0
    }
}

pub const FVG_ABANDONED_TIMEOUT_MS: u64 = 30_000;
pub const MIN_REPLENISHMENT_USD: f64 = 15_000.0;

/// Faz 28: L2 Derinlik Boşluğu (Order Book Fair Value Gap / Vacuum Gap).
#[derive(Debug, Clone, PartialEq)]
pub struct OrderBookFvg {
    pub id: u64,
    /// Boşluğun yönü (`Side::Bid` = Boğa FVG / Alıcı baskını arkası, `Side::Ask` = Ayı FVG / Satıcı baskını arkası)
    pub side: Side,
    /// Boşluğun alt sınır fiyatı
    pub low_price: f64,
    /// Boşluğun üst sınır fiyatı
    pub high_price: f64,
    /// Consequent Encroachment (CE - %50 Denge / Mıknatıs Seviyesi)
    pub consequent_encroachment: f64,
    /// Boşluğu oluşturan piyasa baskını (Sweep) tutarı ($USD$)
    pub sweep_usd: f64,
    /// Oluşturulma zaman damgası (ms)
    pub created_at_ms: u64,
    /// Yenilenme onayı: Piyasa yapıcı botlar arkadan yeni likidite duvarları ördü mü?
    pub is_replenished: bool,
    /// Yenilenme anındaki toplam derinlik ($USD$)
    pub replenished_depth_usd: f64,
    /// Fiyat boşluğu / CE seviyesini test etti mi?
    pub is_retested: bool,
    pub retested_at_ms: Option<u64>,
    /// Boşluk tamamen dolduruldu mu?
    pub is_filled: bool,
    /// 30 saniye içinde test edilmeyip zaman aşımına uğradı mı (Abandoned Gap)?
    pub is_abandoned: bool,
}

impl OrderBookFvg {
    pub fn new(
        id: u64,
        side: Side,
        price_start: f64,
        price_end: f64,
        sweep_usd: f64,
        now_ms: u64,
    ) -> Self {
        let low = price_start.min(price_end);
        let high = price_start.max(price_end);
        let ce = (low + high) * 0.5;
        Self {
            id,
            side,
            low_price: low,
            high_price: high,
            consequent_encroachment: ce,
            sweep_usd,
            created_at_ms: now_ms,
            is_replenished: false,
            replenished_depth_usd: 0.0,
            is_retested: false,
            retested_at_ms: None,
            is_filled: false,
            is_abandoned: false,
        }
    }

    /// Boşluğun genişliğini baz puan (`bps`) cinsinden hesaplar.
    pub fn gap_size_bps(&self) -> f64 {
        if self.consequent_encroachment <= 0.0 {
            return 0.0;
        }
        ((self.high_price - self.low_price) / self.consequent_encroachment) * 10_000.0
    }

    /// Verilen fiyatın boşluk aralığı içinde olup olmadığını kontrol eder.
    pub fn contains_price(&self, price: f64) -> bool {
        price >= self.low_price && price <= self.high_price
    }

    /// FVG'nin aktif (doldurulmamış ve terk edilmemiş) olup olmadığını bildirir.
    pub fn is_active(&self) -> bool {
        !self.is_filled && !self.is_abandoned
    }

    pub fn label_tr(&self) -> &'static str {
        match self.side {
            Side::Bid => "🟢 Boğa FVG (Alıcı Vakumu)",
            Side::Ask => "🔴 Ayı FVG (Satıcı Vakumu)",
        }
    }
}

/// Faz 29.2: TJR Kurulum Modelleri (High-Conviction TJR Setup Kinds).
#[derive(Debug, Clone, PartialEq)]
pub enum TjrSetupKind {
    /// Seans dibi / EQL süpürüldü + alıcı absorpsiyonu + yukarı Delta Reversal + FVG/Direnç hedefi
    BullishSweepAndLong {
        swept_level: f64,
        swept_extreme: f64,
        entry_price: f64,
        stop_loss: f64,
        target_price: f64,
        r_multiple: f64,
        absorption_usd: f64,
        micro_delta_usd: f64,
        timestamp_ms: u64,
    },
    /// Seans tepesi / EQH süpürüldü + satıcı absorpsiyonu + aşağı Delta Reversal + FVG/Destek hedefi
    BearishSweepAndShort {
        swept_level: f64,
        swept_extreme: f64,
        entry_price: f64,
        stop_loss: f64,
        target_price: f64,
        r_multiple: f64,
        absorption_usd: f64,
        micro_delta_usd: f64,
        timestamp_ms: u64,
    },
}

impl TjrSetupKind {
    pub fn direction(&self) -> Side {
        match self {
            TjrSetupKind::BullishSweepAndLong { .. } => Side::Bid,
            TjrSetupKind::BearishSweepAndShort { .. } => Side::Ask,
        }
    }

    pub fn entry_price(&self) -> f64 {
        match self {
            TjrSetupKind::BullishSweepAndLong { entry_price, .. }
            | TjrSetupKind::BearishSweepAndShort { entry_price, .. } => *entry_price,
        }
    }

    pub fn stop_loss(&self) -> f64 {
        match self {
            TjrSetupKind::BullishSweepAndLong { stop_loss, .. }
            | TjrSetupKind::BearishSweepAndShort { stop_loss, .. } => *stop_loss,
        }
    }

    pub fn target_price(&self) -> f64 {
        match self {
            TjrSetupKind::BullishSweepAndLong { target_price, .. }
            | TjrSetupKind::BearishSweepAndShort { target_price, .. } => *target_price,
        }
    }

    pub fn r_multiple(&self) -> f64 {
        match self {
            TjrSetupKind::BullishSweepAndLong { r_multiple, .. }
            | TjrSetupKind::BearishSweepAndShort { r_multiple, .. } => *r_multiple,
        }
    }

    pub fn is_high_rr(&self) -> bool {
        self.r_multiple() >= 2.5
    }

    pub fn absorption_usd(&self) -> f64 {
        match self {
            TjrSetupKind::BullishSweepAndLong { absorption_usd, .. }
            | TjrSetupKind::BearishSweepAndShort { absorption_usd, .. } => *absorption_usd,
        }
    }

    pub fn timestamp_ms(&self) -> u64 {
        match self {
            TjrSetupKind::BullishSweepAndLong { timestamp_ms, .. }
            | TjrSetupKind::BearishSweepAndShort { timestamp_ms, .. } => *timestamp_ms,
        }
    }

    pub fn micro_delta_usd(&self) -> f64 {
        match self {
            TjrSetupKind::BullishSweepAndLong { micro_delta_usd, .. }
            | TjrSetupKind::BearishSweepAndShort { micro_delta_usd, .. } => *micro_delta_usd,
        }
    }

    pub fn swept_level(&self) -> f64 {
        match self {
            TjrSetupKind::BullishSweepAndLong { swept_level, .. }
            | TjrSetupKind::BearishSweepAndShort { swept_level, .. } => *swept_level,
        }
    }

    pub fn swept_extreme(&self) -> f64 {
        match self {
            TjrSetupKind::BullishSweepAndLong { swept_extreme, .. }
            | TjrSetupKind::BearishSweepAndShort { swept_extreme, .. } => *swept_extreme,
        }
    }

    pub fn label_tr(&self) -> &'static str {
        match self {
            TjrSetupKind::BullishSweepAndLong { .. } => "🟢 Bullish Sweep & Long (Dip Dönüşü)",
            TjrSetupKind::BearishSweepAndShort { .. } => "🔴 Bearish Sweep & Short (Tepe Dönüşü)",
        }
    }
}

/// Sayıları virgüllü formata dönüştürür (Örn: 68100.0 -> "68,100").
pub fn format_price_num(price: f64) -> String {
    let int_part = price.round() as i64;
    let s = int_part.to_string();
    let is_negative = s.starts_with('-');
    let digits: Vec<char> = if is_negative {
        s[1..].chars().collect()
    } else {
        s.chars().collect()
    };
    let mut result = String::new();
    if is_negative {
        result.push('-');
    }
    let count = digits.len();
    for (idx, ch) in digits.iter().enumerate() {
        if idx > 0 && (count - idx) % 3 == 0 {
            result.push(',');
        }
        result.push(*ch);
    }
    result
}

/// Faz 30.1: Taktik Trafik Işığı (Traffic Light) Durum Modeli.
///
/// Canlı işlem anında trader'ın metin okuyarak zaman kaybetmesini ("Analysis Paralysis") engeller;
/// 1 saniyede renge bakıp disiplinle karar vermesini sağlar.
#[derive(Debug, Clone, PartialEq)]
pub enum TjrTrafficLightState {
    /// 🟢 3/3 ONAYLI (GİRİŞE HAZIR):
    /// Sweep + L2 tahta absorpsiyonu + alt-saniyelik Delta Reversal teyit edildi.
    ReadyToEnter {
        setup: TjrSetupKind,
        score: u8,
    },
    /// 🟡 EMİLİM BEKLENİYOR:
    /// Sadece sweep var, CVD / Delta Reversal teyitsiz (Erken girme!).
    AwaitingAbsorption {
        side: Side,
        level_label: String,
        sweep_extreme_price: f64,
        swept_center_price: f64,
        elapsed_ms: u64,
    },
    /// 🔴 TUZAK VETOSU:
    /// Breakout veya VacuumCascade modu aktif (Ters işlem açma!).
    TrapVeto {
        reason: String,
        classification: TjrBreakoutClassification,
    },
    /// ⚪ BEKLEMEDE / NÖTR:
    /// Aktif sweep veya veto yok; likidite havuzları izleniyor.
    Neutral,
}

impl TjrTrafficLightState {
    /// 1 saniyede karar verdiren renkli 3 aşamalı durum rozeti.
    pub fn badge_text(&self) -> String {
        match self {
            TjrTrafficLightState::ReadyToEnter { setup, score } => {
                let dir_str = match setup.direction() {
                    Side::Bid => "LONG",
                    Side::Ask => "SHORT",
                };
                format!(
                    "[ 🟢 TJR {}: ${} │ SL: ${} │ TP: ${} (R:R 1:{:.1}) │ Skor: %{} ]",
                    dir_str,
                    format_price_num(setup.entry_price()),
                    format_price_num(setup.stop_loss()),
                    format_price_num(setup.target_price()),
                    setup.r_multiple(),
                    score
                )
            }
            TjrTrafficLightState::AwaitingAbsorption { .. } => {
                "[ 🟡 EMİLİM BEKLENİYOR: Sadece sweep var, CVD teyitsiz (Erken girme!) ]".to_string()
            }
            TjrTrafficLightState::TrapVeto { reason, classification } => {
                match classification {
                    TjrBreakoutClassification::LocalVenueNoiseVeto => {
                        format!("[ 🔴 TUZAK VETOSU: Lokal Borsa Gürültüsü / Çapraz Teyitsiz Fitil ({}) ]", reason)
                    }
                    TjrBreakoutClassification::LeaderImpulseVeto => {
                        format!("[ 🔴 TUZAK VETOSU: Lider Borsa Momentum Akışı Sürüyor ({}) ]", reason)
                    }
                    _ => "[ 🔴 TUZAK VETOSU: Breakout veya VacuumCascade modu aktif (Ters işlem açma!) ]".to_string(),
                }
            }
            TjrTrafficLightState::Neutral => {
                "[ ⚪ TJR BEKLEMEDE: Likidite havuzu veya sweep aranıyor ]".to_string()
            }
        }
    }

    /// Trafik ışığının renk adını döndürür ("green", "yellow", "red", "gray").
    pub fn color_name(&self) -> &'static str {
        match self {
            TjrTrafficLightState::ReadyToEnter { .. } => "green",
            TjrTrafficLightState::AwaitingAbsorption { .. } => "yellow",
            TjrTrafficLightState::TrapVeto { .. } => "red",
            TjrTrafficLightState::Neutral => "gray",
        }
    }
}

/// Faz 29.1: Sweep gerçekleştikten sonra alt-saniyelik Delta Reversal ve Mikro-MSS bekleyen bağlam.
#[derive(Debug, Clone, PartialEq)]
pub struct PendingSweepContext {
    pub swept_kind: LiquidityLevelKind,
    pub swept_center_price: f64,
    pub sweep_extreme_price: f64,
    pub side: Side,
    pub swept_at_ms: u64,
    pub absorption_usd: f64,
    pub confidence_score: u8,
}

/// Faz 29.1: Son 3 saniyelik (`3000 ms`) mikro alıcı/satıcı dengesini izleyen alt-saniyelik takipçi.
#[derive(Debug, Clone)]
pub struct MicroDeltaTracker {
    trades: VecDeque<(u64, bool, f64)>, // (timestamp_ms, is_buy, notional_usd)
}

impl Default for MicroDeltaTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl MicroDeltaTracker {
    pub fn new() -> Self {
        Self {
            trades: VecDeque::with_capacity(500),
        }
    }

    pub fn on_trade(&mut self, is_buy: bool, notional_usd: f64, now_ms: u64) {
        if notional_usd <= 0.0 {
            return;
        }
        self.trades.push_back((now_ms, is_buy, notional_usd));
        self.prune(now_ms);
    }

    pub fn prune(&mut self, now_ms: u64) {
        let cutoff = now_ms.saturating_sub(3_000);
        while let Some(&(ts, _, _)) = self.trades.front() {
            if ts < cutoff {
                self.trades.pop_front();
            } else {
                break;
            }
        }
    }

    /// Son 3 saniyedeki net deltayı (`buy_usd - sell_usd`) döndürür.
    pub fn net_delta_usd(&self, now_ms: u64) -> f64 {
        let cutoff = now_ms.saturating_sub(3_000);
        let mut buy_sum = 0.0;
        let mut sell_sum = 0.0;
        for &(ts, is_buy, notional) in &self.trades {
            if ts >= cutoff {
                if is_buy {
                    buy_sum += notional;
                } else {
                    sell_sum += notional;
                }
            }
        }
        buy_sum - sell_sum
    }

    /// Son 3 saniyedeki alıcı hacim oranını (%0..100) döndürür.
    pub fn buy_ratio_pct(&self, now_ms: u64) -> f64 {
        let cutoff = now_ms.saturating_sub(3_000);
        let mut buy_sum = 0.0;
        let mut sell_sum = 0.0;
        for &(ts, is_buy, notional) in &self.trades {
            if ts >= cutoff {
                if is_buy {
                    buy_sum += notional;
                } else {
                    sell_sum += notional;
                }
            }
        }
        let total = buy_sum + sell_sum;
        if total <= 1e-6 {
            50.0
        } else {
            (buy_sum / total) * 100.0
        }
    }

    pub fn clear(&mut self) {
        self.trades.clear();
    }
}

/// Faz 32.1: Çapraz Borsa Sweep Doğrulama Sonucu.
#[derive(Debug, Clone, PartialEq)]
pub enum CrossVenueValidationResult {
    /// En az 2 borsada seviye delindi ve lider borsa momentumu ters yönde değil.
    Confirmed {
        confirming_venues: Vec<Exchange>,
        consensus_count: usize,
    },
    /// En az 2 borsada aynı seviye delinmedi, hareket lokal borsa fitili / arbitraj tuzağı.
    LocalVenueNoiseVeto {
        active_exchange: Exchange,
        breached_venues: Vec<Exchange>,
        reason: String,
    },
    /// Lider borsada kurumsal momentum sweep yönünde akıyor (önüne atlama vetosu).
    LeaderImpulseVeto {
        leader_exchange: Exchange,
        leader_impulse_dir: i8,
        reason: String,
    },
}

/// Faz 32 & Faz 36: Çapraz Borsa Konsolide Likidite, Eşleme Motoru Zaman Eşitleme ve Baz Makası Normalizasyonu Motoru.
#[derive(Debug, Clone, PartialEq)]
pub struct CrossVenueSweepValidator {
    /// Eşzamanlılık karşılaştırma tolerans penceresi (varsayılan: 300 ms)
    pub sync_window_ms: u64,
    /// Minimum onaylayıcı borsa sayısı (kendisi dahil: varsayılan 2)
    pub min_confirming_venues: usize,
    /// Faz 36.2: Maksimum baz makası toleransı (bps, varsayılan 15.0 bps)
    pub max_basis_spread_bps: f64,
}

impl Default for CrossVenueSweepValidator {
    fn default() -> Self {
        Self::new()
    }
}

impl CrossVenueSweepValidator {
    pub fn new() -> Self {
        Self {
            sync_window_ms: 300,
            min_confirming_venues: 2,
            max_basis_spread_bps: 15.0,
        }
    }

    /// Çapraz borsa likidite ve öncü borsa impuls teyidini doğrular.
    /// - Faz 36.1: Orijinal `matching_engine_ms` zaman damgaları ve NTP drift nötralizasyonu ile saat kaymasını ve ağ gecikmelerini eler.
    /// - Faz 36.2: Farklı borsaların yapısal mutlak dolar fiyat farkını (Basis) normalize ederek fiyata değil seans zirve/dibine olan uzaklık yüzdesine (`distance_bps`) göre teyit yapar.
    pub fn validate_sweep(
        &self,
        active_exchange: Exchange,
        swept_pool: &LiquidityClusterBand,
        lead_lag: &LeadLagRadar,
        now_ms: u64,
    ) -> CrossVenueValidationResult {
        let active_quote = lead_lag.quote_for(active_exchange);
        let active_mid = active_quote.map(|q| q.mid_price).unwrap_or(swept_pool.center_price);
        let active_offset = active_quote.map(|q| q.clock_offset_ema_ms).unwrap_or(0.0);
        let active_engine_ts = if now_ms > 0 {
            now_ms
        } else {
            active_quote.map(|q| q.matching_engine_ms).unwrap_or(0)
        };

        // 1. Faz 32.2 & Faz 36.1: Lider Borsa Momentum / Zıplatma Filtresi (NTP Drift Düzeltmeli)
        // Lider borsada (OKX/Coinbase veya lead-lag öncüsünde) sweep yönünde agresif kırılım devam ediyorsa ters işlem açma!
        let leader_candidates = if let Some(summary) = lead_lag.summary() {
            vec![summary.leader_exchange, Exchange::Okx, Exchange::Coinbase]
        } else {
            vec![Exchange::Okx, Exchange::Coinbase]
        };

        for leader in leader_candidates {
            if leader == active_exchange {
                continue;
            }
            if let Some(leader_q) = lead_lag.quote_for(leader) {
                // Faz 36.1: NTP Drift / Saat kayması nötralizasyonu
                let ntp_drift = leader_q.clock_offset_ema_ms - active_offset;
                let aligned_leader_ts = if leader_q.matching_engine_ms > 0 {
                    (leader_q.matching_engine_ms as f64 + ntp_drift).round().max(0.0) as u64
                } else {
                    leader_q.calibrated_ts_ms
                };

                let time_diff = if active_engine_ts >= aligned_leader_ts {
                    active_engine_ts - aligned_leader_ts
                } else {
                    aligned_leader_ts - active_engine_ts
                };

                if time_diff <= 1_000 {
                    let sweep_side = swept_pool.kind.side();
                    // EQH / Seans Tepesi sweep'i (Side::Ask) -> Short aranır.
                    // Eğer Lider borsa yukarı impuls (last_impulse_dir > 0) üretiyorsa: VETO!
                    if sweep_side == Side::Ask && leader_q.last_impulse_dir > 0 {
                        return CrossVenueValidationResult::LeaderImpulseVeto {
                            leader_exchange: leader,
                            leader_impulse_dir: leader_q.last_impulse_dir,
                            reason: format!(
                                "Lider borsa ({:?}) yukarı yönlü kurumsal alım momentumu sürdürüyor (önüne short açmak veto edildi)",
                                leader
                            ),
                        };
                    }
                    // EQL / Seans Dibi sweep'i (Side::Bid) -> Long aranır.
                    // Eğer Lider borsa aşağı impuls (last_impulse_dir < 0) üretiyorsa: VETO!
                    if sweep_side == Side::Bid && leader_q.last_impulse_dir < 0 {
                        return CrossVenueValidationResult::LeaderImpulseVeto {
                            leader_exchange: leader,
                            leader_impulse_dir: leader_q.last_impulse_dir,
                            reason: format!(
                                "Lider borsa ({:?}) aşağı yönlü kurumsal satış momentumu sürdürüyor (önüne long açmak veto edildi)",
                                leader
                            ),
                        };
                    }
                }
            }
        }

        // 2. Faz 32.1, 36.1 & 36.2: 3-Borsalı Sweep Konsolide Likidite Doğrulaması
        let mut breached_venues = vec![active_exchange];
        let mut active_other_venues_count = 0;

        for &ex in Exchange::ALL {
            if ex == active_exchange {
                continue;
            }
            if let Some(quote) = lead_lag.quote_for(ex) {
                // Faz 36.1: Eşleme Motoru Zaman Damgası (`matching_engine_ms`) ve NTP drift nötralizasyonu
                let ntp_drift = quote.clock_offset_ema_ms - active_offset;
                let aligned_exchange_ts = if quote.matching_engine_ms > 0 {
                    (quote.matching_engine_ms as f64 + ntp_drift).round().max(0.0) as u64
                } else {
                    quote.calibrated_ts_ms
                };

                let time_diff = if active_engine_ts >= aligned_exchange_ts {
                    active_engine_ts - aligned_exchange_ts
                } else {
                    aligned_exchange_ts - active_engine_ts
                };

                // ±300 ms eşzamanlılık penceresi (NTP drift arındırılmış)
                if time_diff <= self.sync_window_ms {
                    active_other_venues_count += 1;

                    // Faz 36.2: Baz Fiyat Makası (Basis Spread) Normalizasyonu
                    // Farklı borsalar arasındaki yapısal mutlak dolar farkını (Basis) elemine ederek,
                    // fiyata değil seans zirve/dibine olan uzaklık yüzdesine (`distance_bps`) göre teyit yapılır.
                    let raw_basis_usd = quote.mid_price - active_mid;
                    let basis_bps = if active_mid > 0.0 {
                        (raw_basis_usd.abs() / active_mid) * 10_000.0
                    } else {
                        0.0
                    };

                    let basis_usd = if basis_bps <= self.max_basis_spread_bps {
                        raw_basis_usd
                    } else {
                        0.0
                    };

                    let normalized_other_bid = quote.best_bid - basis_usd;
                    let normalized_other_ask = quote.best_ask - basis_usd;
                    let normalized_other_mid = quote.mid_price - basis_usd;

                    let sweep_side = swept_pool.kind.side();
                    let breached = match sweep_side {
                        Side::Ask => {
                            // Seans Tepesi: Bazı normalize edilmiş ask veya mid fiyatı havuz bandına (min_price) ulaştı mı?
                            normalized_other_ask >= swept_pool.min_price
                                || normalized_other_mid >= swept_pool.min_price
                                || quote.best_ask >= swept_pool.min_price
                                || quote.mid_price >= swept_pool.min_price
                        }
                        Side::Bid => {
                            // Seans Dibi: Bazı normalize edilmiş bid veya mid fiyatı havuz bandına (max_price) indi mi?
                            normalized_other_bid <= swept_pool.max_price
                                || normalized_other_mid <= swept_pool.max_price
                                || quote.best_bid <= swept_pool.max_price
                                || quote.mid_price <= swept_pool.max_price
                        }
                    };
                    if breached {
                        breached_venues.push(ex);
                    }
                }
            }
        }

        // Eğer diğer büyük borsalardan en az 1 tanesi aktifse ama toplam delinen borsa < min_confirming_venues (2) ise:
        // Lokal Borsa Gürültüsü / Arbitraj Tuzağı Vetosu!
        if active_other_venues_count > 0 && breached_venues.len() < self.min_confirming_venues {
            let reason = format!(
                "Sweep yalnızca {:?} üzerinde gerçekleşti; diğer aktif borsalar ({}) seviyeyi delmedi (Lokal Borsa Gürültüsü / Arbitraj Tuzağı)",
                active_exchange,
                active_other_venues_count
            );
            return CrossVenueValidationResult::LocalVenueNoiseVeto {
                active_exchange,
                breached_venues,
                reason,
            };
        }

        CrossVenueValidationResult::Confirmed {
            consensus_count: breached_venues.len(),
            confirming_venues: breached_venues,
        }
    }
}

/// Faz 26: İzole Gözlemci (Observer) Mimarili TJR & Smart Money Concepts Motoru (`TjrEngine`).
///
/// Mevcut `network.rs` veya `orderbook.rs` sıcak yoluna (hot-path) sıfır tahsisli maliyet getirir;
/// sadece fiyat hareketlerinde ve kurumsal L2 kale değişimlerinde çalışır.
#[derive(Debug, Clone)]
pub struct TjrEngine {
    /// Aktif takip edilen likidite yoğunluk bantları (EQH, EQL, PDH, PDL, Session High/Low, Kaleler)
    pub active_pools: Vec<LiquidityClusterBand>,
    /// Seansın en yüksek fiyatı ve zaman damgası
    pub session_high: Option<(f64, u64)>,
    /// Seansın en düşük fiyatı ve zaman damgası
    pub session_low: Option<(f64, u64)>,
    /// Dünün referans en yüksek/en düşük fiyatları (varsa)
    pub previous_day_high: Option<f64>,
    pub previous_day_low: Option<f64>,
    /// Son süpürülen likidite bandı
    pub last_swept_pool: Option<LiquidityClusterBand>,
    /// Son süpürme zaman damgası (ms)
    pub last_sweep_ms: Option<u64>,
    /// Maksimum havuz kapasitesi
    pub max_pools: usize,
    /// Faz 27: En son üretilen TJR Kırılım / Dönüş Kurulum Sinyali
    pub last_signal: Option<TjrSetupSignal>,
    /// Faz 27: Son sinyal geçmişi (maksimum 32 adet)
    pub signal_history: Vec<TjrSetupSignal>,
    /// Faz 28: Aktif takip edilen L2 Derinlik Boşlukları (FVG)
    pub active_fvgs: Vec<OrderBookFvg>,
    /// Artımlı FVG ID sayacı
    pub next_fvg_id: u64,
    /// Faz 29.1: Alt-saniyelik (3000 ms) mikro delta akış takipçisi
    pub micro_delta: MicroDeltaTracker,
    /// Faz 29.1: Sweep sonrası mikro-reversal bekleyen potansiyel kurulum bağlamı
    pub pending_sweep_setup: Option<PendingSweepContext>,
    /// Faz 29.2: En son teyit edilen yüksek R:R TJR kurulumu
    pub last_confirmed_setup: Option<TjrSetupKind>,
    /// Faz 29.2: TJR kurulum geçmişi (maksimum 32 adet)
    pub setup_history: Vec<TjrSetupKind>,
    /// Faz 32: Çapraz borsa konsolide likidite & arbitraj doğrulama motoru
    pub cross_venue_validator: CrossVenueSweepValidator,
}

impl Default for TjrEngine {
    fn default() -> Self {
        Self::new(32)
    }
}

impl TjrEngine {
    pub fn new(max_pools: usize) -> Self {
        Self {
            active_pools: Vec::with_capacity(max_pools.max(8)),
            session_high: None,
            session_low: None,
            previous_day_high: None,
            previous_day_low: None,
            last_swept_pool: None,
            last_sweep_ms: None,
            max_pools: max_pools.max(8),
            last_signal: None,
            signal_history: Vec::with_capacity(32),
            active_fvgs: Vec::with_capacity(16),
            next_fvg_id: 0,
            micro_delta: MicroDeltaTracker::new(),
            pending_sweep_setup: None,
            last_confirmed_setup: None,
            setup_history: Vec::with_capacity(32),
            cross_venue_validator: CrossVenueSweepValidator::new(),
        }
    }

    /// Dünün yüksek ve düşük seviyelerini (PDH/PDL) ayarlar veya günceller.
    pub fn set_previous_day_levels(&mut self, pdh: f64, pdl: f64) {
        if pdh > 0.0 {
            self.previous_day_high = Some(pdh);
            self.add_or_update_pool(pdh, 10.0, 500_000.0, LiquidityLevelKind::PreviousDayHigh);
        }
        if pdl > 0.0 {
            self.previous_day_low = Some(pdl);
            self.add_or_update_pool(pdl, 10.0, 500_000.0, LiquidityLevelKind::PreviousDayLow);
        }
    }

    /// Yeni bir likidite havuzunu listeye ekler veya mevcut $\pm 10\text{ bps}$ bandı günceller.
    pub fn add_or_update_pool(
        &mut self,
        price: f64,
        tolerance_bps: f64,
        notional_usd: f64,
        kind: LiquidityLevelKind,
    ) {
        if price <= 0.0 {
            return;
        }

        // Eğer mevcut havuzlardan birinin tolerans bandı içindeyse, havuzu güçlendir
        for pool in &mut self.active_pools {
            if pool.kind == kind && pool.contains_price(price) {
                pool.touch_count += 1;
                if matches!(kind, LiquidityLevelKind::FortressSupport | LiquidityLevelKind::FortressResistance) {
                    pool.total_notional_usd = notional_usd;
                } else {
                    pool.total_notional_usd += notional_usd;
                }
                pool.center_price = (pool.center_price + price) * 0.5;
                let delta = pool.center_price * (pool.tolerance_bps / 10_000.0);
                pool.min_price = (pool.center_price - delta).max(0.0);
                pool.max_price = pool.center_price + delta;
                return;
            }
        }

        // Yeni havuz bandı ekle
        if self.active_pools.len() >= self.max_pools {
            // Süpürülmüş veya dokunma sayısı en az olanı çıkar
            if let Some(pos) = self.active_pools.iter().position(|p| p.is_swept) {
                self.active_pools.swap_remove(pos);
            } else if let Some(min_idx) = self
                .active_pools
                .iter()
                .enumerate()
                .min_by_key(|(_, p)| p.touch_count)
                .map(|(idx, _)| idx)
            {
                self.active_pools.swap_remove(min_idx);
            }
        }

        self.active_pools.push(LiquidityClusterBand::new(
            price,
            tolerance_bps,
            notional_usd,
            kind,
        ));
    }

    /// L2 Emir Defterindeki en kalın kaleleri (`find_liquidity_fortresses`) tarayarak
    /// kurumsal likidite havuzlarıyla eşleştirir (`26.2`).
    pub fn sync_orderbook_fortresses(&mut self, clusters: &LiquidityClusters) {
        if let Some(supp) = &clusters.support {
            self.add_or_update_pool(
                supp.price,
                10.0,
                supp.notional_usd,
                LiquidityLevelKind::FortressSupport,
            );
        }
        if let Some(res) = &clusters.resistance {
            self.add_or_update_pool(
                res.price,
                10.0,
                res.notional_usd,
                LiquidityLevelKind::FortressResistance,
            );
        }
    }

    /// Gerçekleşen her işlemde (`Trade`) seansın tepe/dip seviyelerini ve sweep durumunu değerlendirir (`26.1`).
    ///
    /// Eğer bir likidite havuzu süpürüldüyse `Some(&LiquidityClusterBand)` döndürür.
    pub fn on_trade_tick(&mut self, price: f64, notional_usd: f64, now_ms: u64) -> Option<LiquidityClusterBand> {
        if price <= 0.0 {
            return None;
        }

        let mut is_new_extreme = false;

        // 1. Seans Zirvesi (Session High) Takibi
        match self.session_high {
            Some((high, _)) if price > high => {
                self.session_high = Some((price, now_ms));
                self.add_or_update_pool(price, 10.0, notional_usd, LiquidityLevelKind::SessionHigh);
                is_new_extreme = true;
            }
            None => {
                self.session_high = Some((price, now_ms));
                self.add_or_update_pool(price, 10.0, notional_usd, LiquidityLevelKind::SessionHigh);
                is_new_extreme = true;
            }
            _ => {}
        }

        // 2. Seans Dibi (Session Low) Takibi
        match self.session_low {
            Some((low, _)) if price < low => {
                self.session_low = Some((price, now_ms));
                self.add_or_update_pool(price, 10.0, notional_usd, LiquidityLevelKind::SessionLow);
                is_new_extreme = true;
            }
            None => {
                self.session_low = Some((price, now_ms));
                self.add_or_update_pool(price, 10.0, notional_usd, LiquidityLevelKind::SessionLow);
                is_new_extreme = true;
            }
            _ => {}
        }

        // 3. Eşit Tepe (EQH) ve Eşit Dip (EQL) Tespiti:
        // Eğer bu tick yeni bir zirve/dip oluşturmadıysa ve fiyat mevcut bir tepe/dibe retest yapıyorsa touch_count artırılır
        if !is_new_extreme {
            for pool in &mut self.active_pools {
                if !pool.is_swept && pool.contains_price(price) {
                    pool.touch_count += 1;
                    pool.total_notional_usd += notional_usd;
                    if pool.touch_count >= 2 {
                        if pool.kind == LiquidityLevelKind::SessionHigh {
                            pool.kind = LiquidityLevelKind::EqualHighs;
                        } else if pool.kind == LiquidityLevelKind::SessionLow {
                            pool.kind = LiquidityLevelKind::EqualLows;
                        }
                    }
                }
            }
        }

        // 4. Havuzların süpürülme (Sweep) kontrolü
        let mut swept_match = None;
        for pool in &mut self.active_pools {
            if pool.evaluate_sweep(price, now_ms) {
                self.last_swept_pool = Some(pool.clone());
                self.last_sweep_ms = Some(now_ms);
                swept_match = Some(pool.clone());
                break;
            }
        }

        swept_match
    }

    /// Mevcut fiyata en yakın aktif (süpürülmemiş) üst ve alt likidite havuzlarını döndürür.
    pub fn nearest_unswept_pools(&self, current_price: f64) -> (Option<&LiquidityClusterBand>, Option<&LiquidityClusterBand>) {
        if current_price <= 0.0 {
            return (None, None);
        }

        let mut above: Option<&LiquidityClusterBand> = None;
        let mut below: Option<&LiquidityClusterBand> = None;

        for pool in &self.active_pools {
            if pool.is_swept {
                continue;
            }
            if pool.center_price > current_price {
                if let Some(cur) = above {
                    if pool.center_price < cur.center_price {
                        above = Some(pool);
                    }
                } else {
                    above = Some(pool);
                }
            } else if pool.center_price < current_price {
                if let Some(cur) = below {
                    if pool.center_price > cur.center_price {
                        below = Some(pool);
                    }
                } else {
                    below = Some(pool);
                }
            }
        }

        (above, below)
    }

    /// Faz 27.1: Makro Rejim Korumalı Kırılım Ayrıştırıcı (Sweep vs Real Breakout).
    ///
    /// Süpürülen bir havuzun gerçek bir trend devam kırılımı mı (`RealBreakout`),
    /// yoksa sahte bir likidite avı tuzağı mı (`LiquiditySweepTrap`) olduğunu
    /// OBI, CVD ve mikro yapı rejimini entegre ederek ayrıştırır.
    pub fn classify_breakout_vs_sweep(
        &self,
        swept_pool: &LiquidityClusterBand,
        trade_price: f64,
        trade_notional_usd: f64,
        obi: f64,
        cvd_ratio: (f64, f64),
        regime: SpotRegimeKind,
        realized_volatility_bps: f64,
        baseline_volatility_bps: f64,
        has_iceberg: bool,
        now_ms: u64,
    ) -> TjrSetupSignal {
        self.classify_breakout_vs_sweep_cross_venue(
            swept_pool,
            trade_price,
            trade_notional_usd,
            obi,
            cvd_ratio,
            regime,
            realized_volatility_bps,
            baseline_volatility_bps,
            has_iceberg,
            Exchange::Binance,
            None,
            now_ms,
        )
    }

    /// Faz 32: Çapraz borsa L2 teyitli ve öncü borsa impuls filtreli Sweep vs Breakout sınıflandırması.
    pub fn classify_breakout_vs_sweep_cross_venue(
        &self,
        swept_pool: &LiquidityClusterBand,
        trade_price: f64,
        trade_notional_usd: f64,
        obi: f64,
        cvd_ratio: (f64, f64),
        regime: SpotRegimeKind,
        realized_volatility_bps: f64,
        baseline_volatility_bps: f64,
        has_iceberg: bool,
        active_exchange: Exchange,
        lead_lag: Option<&LeadLagRadar>,
        now_ms: u64,
    ) -> TjrSetupSignal {
        let pool_side = swept_pool.kind.side();
        let is_upside = pool_side == Side::Ask;

        // 1. Kuant Eleştirisi Güvenlik Filtresi: Rejim ve Aşırı Volatilite Vetosu
        let is_volatility_extreme = realized_volatility_bps >= (baseline_volatility_bps * 3.0).max(25.0);
        let is_cascade_in_sweep_dir = match (regime, pool_side) {
            (SpotRegimeKind::VacuumCascade { side: Side::Ask }, Side::Ask) => true,
            (SpotRegimeKind::VacuumCascade { side: Side::Bid }, Side::Bid) => true,
            _ => false,
        };

        if is_volatility_extreme || is_cascade_in_sweep_dir {
            return TjrSetupSignal {
                direction: pool_side,
                swept_kind: swept_pool.kind,
                classification: TjrBreakoutClassification::VetoedByRegime,
                confidence_score: 0,
                swept_price: swept_pool.center_price,
                absorption_usd: 0.0,
                obi,
                cvd_ratio,
                timestamp_ms: now_ms,
                reason: if is_cascade_in_sweep_dir {
                    "Vakum kaskadı (şelale/roket) rejiminde trend önüne atlanamaz!".to_string()
                } else {
                    format!(
                        "Aşırı volatilite ({:.1} bps >= 3x baz) nedeniyle ters yönlü sweep veto edildi!",
                        realized_volatility_bps
                    )
                },
            };
        }

        // 2. Faz 32: Çapraz Borsa Konsolide Likidite & Lider Borsa İmpuls Doğrulaması
        let mut consensus_bonus: u8 = 0;
        if let Some(radar) = lead_lag {
            let validation = self.cross_venue_validator.validate_sweep(
                active_exchange,
                swept_pool,
                radar,
                now_ms,
            );
            match validation {
                CrossVenueValidationResult::LocalVenueNoiseVeto { reason, .. } => {
                    return TjrSetupSignal {
                        direction: pool_side,
                        swept_kind: swept_pool.kind,
                        classification: TjrBreakoutClassification::LocalVenueNoiseVeto,
                        confidence_score: 0,
                        swept_price: swept_pool.center_price,
                        absorption_usd: 0.0,
                        obi,
                        cvd_ratio,
                        timestamp_ms: now_ms,
                        reason,
                    };
                }
                CrossVenueValidationResult::LeaderImpulseVeto { reason, .. } => {
                    return TjrSetupSignal {
                        direction: pool_side,
                        swept_kind: swept_pool.kind,
                        classification: TjrBreakoutClassification::LeaderImpulseVeto,
                        confidence_score: 0,
                        swept_price: swept_pool.center_price,
                        absorption_usd: 0.0,
                        obi,
                        cvd_ratio,
                        timestamp_ms: now_ms,
                        reason,
                    };
                }
                CrossVenueValidationResult::Confirmed { consensus_count, .. } => {
                    if consensus_count >= 3 {
                        consensus_bonus = 5;
                    }
                }
            }
        }

        // 3. Gerçek Kırılım (Real Breakout) Tespiti:
        let (buyer_pct, seller_pct) = cvd_ratio;
        let is_real_breakout = if is_upside {
            obi >= 0.70 && buyer_pct >= 65.0 && trade_price >= swept_pool.max_price
        } else {
            obi <= -0.70 && seller_pct >= 65.0 && trade_price <= swept_pool.min_price
        };

        if is_real_breakout {
            return TjrSetupSignal {
                direction: if is_upside { Side::Bid } else { Side::Ask },
                swept_kind: swept_pool.kind,
                classification: TjrBreakoutClassification::RealBreakout,
                confidence_score: 85,
                swept_price: swept_pool.center_price,
                absorption_usd: trade_notional_usd,
                obi,
                cvd_ratio,
                timestamp_ms: now_ms,
                reason: format!(
                    "{} aşıldı: OBI {:+.2} + CVD %{:.0} ile gerçek kırılım teyit edildi.",
                    swept_pool.kind.label_tr(),
                    obi,
                    if is_upside { buyer_pct } else { seller_pct }
                ),
            };
        }

        // 4. Likidite Avı Tuzağı (Liquidity Sweep Trap) Tespiti:
        let favorable_obi = if is_upside { -obi } else { obi };
        let is_sweep_trap = if is_upside {
            favorable_obi > 0.05
                || has_iceberg
                || matches!(regime, SpotRegimeKind::InstitutionalAbsorption { side: Side::Ask })
        } else {
            favorable_obi > 0.05
                || has_iceberg
                || matches!(regime, SpotRegimeKind::InstitutionalAbsorption { side: Side::Bid })
        };

        if is_sweep_trap {
            let total_absorption = swept_pool.total_notional_usd.max(trade_notional_usd);
            let score = TjrSetupSignal::compute_confidence_score(
                total_absorption,
                favorable_obi,
                has_iceberg,
                regime,
            )
            .saturating_add(consensus_bonus)
            .min(100);

            return TjrSetupSignal {
                direction: pool_side,
                swept_kind: swept_pool.kind,
                classification: TjrBreakoutClassification::LiquiditySweepTrap,
                confidence_score: score,
                swept_price: swept_pool.center_price,
                absorption_usd: total_absorption,
                obi,
                cvd_ratio,
                timestamp_ms: now_ms,
                reason: format!(
                    "🎯 {} süpürüldü! Kurumsal emilim (${:.0}k) ve OBI dönüşü ({:+.2}) ile TJR tuzak kurulumu onaylandı.",
                    swept_pool.kind.label_tr(),
                    total_absorption / 1000.0,
                    obi
                ),
            };
        }

        // 5. Belirsiz / Yetersiz Konfluens
        TjrSetupSignal {
            direction: pool_side,
            swept_kind: swept_pool.kind,
            classification: TjrBreakoutClassification::Indeterminate,
            confidence_score: 30,
            swept_price: swept_pool.center_price,
            absorption_usd: trade_notional_usd,
            obi,
            cvd_ratio,
            timestamp_ms: now_ms,
            reason: "Seviye temas etti ancak kırılım veya dönüş için henüz yeterli konfluens yok.".to_string(),
        }
    }

    /// Yeni bir TJR sinyalini kaydeder ve geçmiş penceresini günceller.
    pub fn record_signal(&mut self, signal: TjrSetupSignal) {
        self.last_signal = Some(signal.clone());
        if self.signal_history.len() >= 32 {
            self.signal_history.remove(0);
        }
        self.signal_history.push(signal);
    }

    /// TUI veya bildirimler için tek satırlık likidite havuz durum rozeti üretir.
    pub fn summary_badge(&self, current_price: f64) -> String {
        let unswept_count = self.active_pools.iter().filter(|p| !p.is_swept).count();
        let (above, below) = self.nearest_unswept_pools(current_price);

        let above_str = above
            .map(|a| format!("Üst: ${:.2} ({}bps)", a.center_price, a.distance_bps(current_price).round()))
            .unwrap_or_else(|| "Üst: -".to_string());

        let below_str = below
            .map(|b| format!("Alt: ${:.2} ({}bps)", b.center_price, b.distance_bps(current_price).round()))
            .unwrap_or_else(|| "Alt: -".to_string());

        let signal_str = if let Some(sig) = &self.last_signal {
            match sig.classification {
                TjrBreakoutClassification::LiquiditySweepTrap => {
                    format!(" │ 🎯 TUZAK [{} Güven:%{}]", sig.swept_kind.label_tr(), sig.confidence_score)
                }
                TjrBreakoutClassification::RealBreakout => {
                    format!(" │ 🚀 KIRILIM [{}]", sig.swept_kind.label_tr())
                }
                TjrBreakoutClassification::VetoedByRegime => {
                    " │ ⚠️ REJİM VETOSU".to_string()
                }
                TjrBreakoutClassification::LocalVenueNoiseVeto => {
                    " │ 🔇 LOKAL GÜRÜLTÜ VETOSU".to_string()
                }
                TjrBreakoutClassification::LeaderImpulseVeto => {
                    " │ 👑 LİDER BORSA VETOSU".to_string()
                }
                TjrBreakoutClassification::Indeterminate => String::new(),
            }
        } else {
            String::new()
        };

        let fvg_str = if let Some(fvg) = self.nearest_active_fvg(current_price) {
            format!(" │ 🕳️ FVG: CE ${:.2} ({}bps)", fvg.consequent_encroachment, fvg.gap_size_bps().round())
        } else {
            String::new()
        };

        let setup_str = if let Some(setup) = &self.last_confirmed_setup {
            format!(
                " │ 🎯 TJR MSS: {} @ ${:.2} (SL: ${:.2} │ TP: ${:.2} │ R:R 1:{:.1})",
                match setup {
                    TjrSetupKind::BullishSweepAndLong { .. } => "LONG",
                    TjrSetupKind::BearishSweepAndShort { .. } => "SHORT",
                },
                setup.entry_price(),
                setup.stop_loss(),
                setup.target_price(),
                setup.r_multiple()
            )
        } else {
            String::new()
        };

        format!(
            "🏛️ TJR Likidite: {} Havuz │ {} │ {}{}{}{}",
            unswept_count, above_str, below_str, signal_str, fvg_str, setup_str
        )
    }

    /// Faz 29.1: Bir likidite tuzağı sweep'i gerçekleştiğinde potansiyel MSS için kurulumu kurar (arm eder).
    pub fn arm_pending_sweep(
        &mut self,
        swept_kind: LiquidityLevelKind,
        swept_center_price: f64,
        sweep_extreme_price: f64,
        side: Side,
        absorption_usd: f64,
        confidence_score: u8,
        now_ms: u64,
    ) {
        self.last_confirmed_setup = None;
        self.pending_sweep_setup = Some(PendingSweepContext {
            swept_kind,
            swept_center_price,
            sweep_extreme_price,
            side,
            swept_at_ms: now_ms,
            absorption_usd,
            confidence_score,
        });
    }

    /// Faz 29.1: Mikro-Kademe Karşı İtme (Sub-Second Delta Reversal) & Düşük Stoplu MSS Kontrolü.
    ///
    /// Fiyatın 1 dakikalık uzak swing desteğini kırmasını beklemek yerine,
    /// L2 tahtasında ilk 3 kademede karşıt agresif emirlerin bastığı ve fiyatın fitil ucundan döndüğü anda
    /// dar stoplu ve $R:R \ge 1:2.0$ (tercihen $\ge 2.5$) oranlı erken giriş (`TjrSetupKind`) üretir.
    pub fn evaluate_delta_reversal_mss(
        &mut self,
        current_price: f64,
        realized_sigma_bps: f64,
        now_ms: u64,
    ) -> Option<TjrSetupKind> {
        let pending = self.pending_sweep_setup.clone()?;

        // 10 saniyeden uzun süre reaksiyon gelmezse zaman aşımına uğrat
        if now_ms.saturating_sub(pending.swept_at_ms) > 10_000 {
            self.pending_sweep_setup = None;
            return None;
        }

        let sigma = realized_sigma_bps.clamp(3.0, 30.0);
        let buffer_pct = (sigma * 1.5) / 10_000.0;

        match pending.side {
            Side::Bid => {
                // Dip Sweep'i (Boğa Dönüşü Beklentisi)
                if current_price < pending.sweep_extreme_price {
                    if let Some(p) = self.pending_sweep_setup.as_mut() {
                        p.sweep_extreme_price = current_price;
                    }
                    return None;
                }

                let bounce_bps = ((current_price - pending.sweep_extreme_price) / pending.sweep_extreme_price) * 10_000.0;
                let micro_delta = self.micro_delta.net_delta_usd(now_ms);
                let buy_pct = self.micro_delta.buy_ratio_pct(now_ms);

                if bounce_bps >= 2.0 && (buy_pct >= 60.0 || micro_delta > 15_000.0) {
                    let entry_price = current_price;
                    let stop_loss = pending.sweep_extreme_price * (1.0 - buffer_pct);
                    let stop_distance = (entry_price - stop_loss).max(1e-6);

                    let target_price = if let Some(fvg) = self.nearest_active_fvg(entry_price) {
                        if fvg.consequent_encroachment > entry_price {
                            fvg.consequent_encroachment
                        } else {
                            self.nearest_unswept_pools(entry_price)
                                .0
                                .map(|p| p.center_price)
                                .unwrap_or(entry_price + stop_distance * 3.0)
                        }
                    } else {
                        self.nearest_unswept_pools(entry_price)
                            .0
                            .map(|p| p.center_price)
                            .unwrap_or(entry_price + stop_distance * 3.0)
                    };

                    let reward_distance = (target_price - entry_price).max(0.0);
                    let r_multiple = reward_distance / stop_distance;

                    if r_multiple >= 2.0 {
                        let setup = TjrSetupKind::BullishSweepAndLong {
                            swept_level: pending.swept_center_price,
                            swept_extreme: pending.sweep_extreme_price,
                            entry_price,
                            stop_loss,
                            target_price,
                            r_multiple,
                            absorption_usd: pending.absorption_usd,
                            micro_delta_usd: micro_delta,
                            timestamp_ms: now_ms,
                        };

                        self.last_confirmed_setup = Some(setup.clone());
                        if self.setup_history.len() >= 32 {
                            self.setup_history.remove(0);
                        }
                        self.setup_history.push(setup.clone());
                        self.pending_sweep_setup = None;
                        return Some(setup);
                    }
                }
            }
            Side::Ask => {
                // Tepe Sweep'i (Ayı Dönüşü Beklentisi)
                if current_price > pending.sweep_extreme_price {
                    if let Some(p) = self.pending_sweep_setup.as_mut() {
                        p.sweep_extreme_price = current_price;
                    }
                    return None;
                }

                let drop_bps = ((pending.sweep_extreme_price - current_price) / pending.sweep_extreme_price) * 10_000.0;
                let micro_delta = self.micro_delta.net_delta_usd(now_ms);
                let buy_pct = self.micro_delta.buy_ratio_pct(now_ms);
                let sell_pct = 100.0 - buy_pct;

                if drop_bps >= 2.0 && (sell_pct >= 60.0 || micro_delta < -15_000.0) {
                    let entry_price = current_price;
                    let stop_loss = pending.sweep_extreme_price * (1.0 + buffer_pct);
                    let stop_distance = (stop_loss - entry_price).max(1e-6);

                    let target_price = if let Some(fvg) = self.nearest_active_fvg(entry_price) {
                        if fvg.consequent_encroachment < entry_price {
                            fvg.consequent_encroachment
                        } else {
                            self.nearest_unswept_pools(entry_price)
                                .1
                                .map(|p| p.center_price)
                                .unwrap_or(entry_price - stop_distance * 3.0)
                        }
                    } else {
                        self.nearest_unswept_pools(entry_price)
                            .1
                            .map(|p| p.center_price)
                            .unwrap_or(entry_price - stop_distance * 3.0)
                    };

                    let reward_distance = (entry_price - target_price).max(0.0);
                    let r_multiple = reward_distance / stop_distance;

                    if r_multiple >= 2.0 {
                        let setup = TjrSetupKind::BearishSweepAndShort {
                            swept_level: pending.swept_center_price,
                            swept_extreme: pending.sweep_extreme_price,
                            entry_price,
                            stop_loss,
                            target_price,
                            r_multiple,
                            absorption_usd: pending.absorption_usd,
                            micro_delta_usd: micro_delta,
                            timestamp_ms: now_ms,
                        };

                        self.last_confirmed_setup = Some(setup.clone());
                        if self.setup_history.len() >= 32 {
                            self.setup_history.remove(0);
                        }
                        self.setup_history.push(setup.clone());
                        self.pending_sweep_setup = None;
                        return Some(setup);
                    }
                }
            }
        }

        None
    }

    /// Faz 30.1: Canlı piyasa stresinde trader'ın metin okuyarak zaman kaybetmesini ("Analysis Paralysis")
    /// engelleyen ve 1 saniyede renkli durum teyidi veren Taktik Trafik Işığı Durumu.
    pub fn traffic_light_state(&self, now_ms: u64) -> TjrTrafficLightState {
        // 1. 🔴 TUZAK VETOSU: Eğer son sinyalde gerçek kırılım (RealBreakout) veya rejim/volatilite vetosu varsa
        // ve 30 saniye içindeyse öncelikli olarak TUZAK VETOSU verilir (Bıçak tutma!).
        if let Some(sig) = &self.last_signal {
            let elapsed = now_ms.saturating_sub(sig.timestamp_ms);
            if elapsed <= 30_000 {
                match sig.classification {
                    TjrBreakoutClassification::RealBreakout
                    | TjrBreakoutClassification::VetoedByRegime
                    | TjrBreakoutClassification::LocalVenueNoiseVeto
                    | TjrBreakoutClassification::LeaderImpulseVeto => {
                        return TjrTrafficLightState::TrapVeto {
                            reason: sig.reason.clone(),
                            classification: sig.classification,
                        };
                    }
                    _ => {}
                }
            }
        }

        // 2. 🟢 3/3 ONAYLI (GİRİŞE HAZIR):
        // Son teyit edilen MSS kurulumu geçerliyse (son 60 saniye içinde)
        if let Some(setup) = &self.last_confirmed_setup {
            let elapsed = now_ms.saturating_sub(setup.timestamp_ms());
            if elapsed <= 60_000 {
                let base_score: u8 = 75;
                let rr_bonus = ((setup.r_multiple() - 2.0).max(0.0) * 10.0).min(15.0) as u8;
                let abs_bonus = if setup.absorption_usd() >= 50_000.0 { 5 } else { 0 };
                let score = (base_score + rr_bonus + abs_bonus).clamp(70, 99);
                return TjrTrafficLightState::ReadyToEnter {
                    setup: setup.clone(),
                    score,
                };
            }
        }

        // 3. 🟡 EMİLİM BEKLENİYOR:
        // Sweep gerçekleşti ancak CVD/delta teyidi bekleniyor (son 10 saniye içinde)
        if let Some(pending) = &self.pending_sweep_setup {
            let elapsed_ms = now_ms.saturating_sub(pending.swept_at_ms);
            if elapsed_ms <= 10_000 {
                return TjrTrafficLightState::AwaitingAbsorption {
                    side: pending.side,
                    level_label: pending.swept_kind.label_tr().to_string(),
                    sweep_extreme_price: pending.sweep_extreme_price,
                    swept_center_price: pending.swept_center_price,
                    elapsed_ms,
                };
            }
        }

        // 4. ⚪ NÖTR / BEKLEMEDE
        TjrTrafficLightState::Neutral
    }

    /// Faz 28.1: Balina piyasa baskınında (`Whale Market Sweep`) aniden sıfırlanan kademelerden
    /// L2 Derinlik Boşluğu (`OrderBookFvg`) üretir ve kaydeder.
    pub fn on_market_sweep(
        &mut self,
        side: Side,
        price_start: f64,
        price_end: f64,
        total_usd: f64,
        now_ms: u64,
    ) -> Option<OrderBookFvg> {
        let diff_bps = ((price_end - price_start).abs() / price_start.max(1.0)) * 10_000.0;
        if diff_bps < 2.0 || total_usd < 10_000.0 {
            return None;
        }

        self.next_fvg_id += 1;
        let fvg = OrderBookFvg::new(
            self.next_fvg_id,
            side,
            price_start,
            price_end,
            total_usd,
            now_ms,
        );

        if self.active_fvgs.len() >= 16 {
            if let Some(pos) = self.active_fvgs.iter().position(|f| !f.is_active()) {
                self.active_fvgs.swap_remove(pos);
            } else {
                self.active_fvgs.remove(0);
            }
        }

        self.active_fvgs.push(fvg.clone());
        Some(fvg)
    }

    /// Faz 28.2: Yenilenme Hızı Filtresi (Replenishment Rate) & 30 Saniye Zaman Aşımı.
    ///
    /// - Boşluğun arkasına yeni destek/direnç duvarları örüldüğünü (`is_replenished`) doğrular.
    /// - 30 saniye içinde test edilmeyen boşlukları `is_abandoned = true` yaparak iptal eder.
    pub fn check_fvg_replenishment(&mut self, book: &OrderBook, now_ms: u64) {
        for fvg in &mut self.active_fvgs {
            if !fvg.is_active() {
                continue;
            }

            // 1. Zaman Aşımı Kontrolü (30 saniye)
            if now_ms.saturating_sub(fvg.created_at_ms) >= FVG_ABANDONED_TIMEOUT_MS && !fvg.is_retested {
                fvg.is_abandoned = true;
                continue;
            }

            // 2. Yenilenme Kontrolü (Replenishment Check)
            if !fvg.is_replenished {
                let mut depth_usd = 0.0;
                match fvg.side {
                    Side::Bid => {
                        // Boğa FVG: Alıcı tarafına (bids) yeni destek dizildi mi?
                        for (p, &q) in book.bids.iter().rev().take(10) {
                            if p.0 >= fvg.low_price * 0.999 && p.0 <= fvg.high_price * 1.001 {
                                depth_usd += p.0 * q;
                            }
                        }
                    }
                    Side::Ask => {
                        // Ayı FVG: Satıcı tarafına (asks) yeni direnç dizildi mi?
                        for (p, &q) in book.asks.iter().take(10) {
                            if p.0 >= fvg.low_price * 0.999 && p.0 <= fvg.high_price * 1.001 {
                                depth_usd += p.0 * q;
                            }
                        }
                    }
                }

                if depth_usd >= MIN_REPLENISHMENT_USD || depth_usd >= fvg.sweep_usd * 0.05 {
                    fvg.is_replenished = true;
                    fvg.replenished_depth_usd = depth_usd;
                }
            }
        }
    }

    /// Fiyat hareket ettikçe FVG retest ve fill durumunu günceller.
    pub fn on_price_tick_fvgs(&mut self, price: f64, now_ms: u64) -> Option<OrderBookFvg> {
        let mut retested_fvg = None;
        for fvg in &mut self.active_fvgs {
            if !fvg.is_active() {
                continue;
            }

            if now_ms.saturating_sub(fvg.created_at_ms) >= FVG_ABANDONED_TIMEOUT_MS && !fvg.is_retested {
                fvg.is_abandoned = true;
                continue;
            }

            let reached_ce = match fvg.side {
                Side::Bid => price <= fvg.consequent_encroachment,
                Side::Ask => price >= fvg.consequent_encroachment,
            };

            if fvg.is_replenished && !fvg.is_retested && fvg.contains_price(price) && reached_ce {
                fvg.is_retested = true;
                fvg.retested_at_ms = Some(now_ms);
                retested_fvg = Some(fvg.clone());
            }

            let is_filled = match fvg.side {
                Side::Bid => price <= fvg.low_price,
                Side::Ask => price >= fvg.high_price,
            };
            if is_filled {
                fvg.is_filled = true;
            }
        }

        retested_fvg
    }

    /// Mevcut fiyata en yakın aktif ve yenilenmiş FVG'yi döndürür.
    pub fn nearest_active_fvg(&self, current_price: f64) -> Option<&OrderBookFvg> {
        let mut best: Option<&OrderBookFvg> = None;
        let mut min_dist = f64::MAX;

        for fvg in &self.active_fvgs {
            if fvg.is_active() && fvg.is_replenished {
                let dist = (fvg.consequent_encroachment - current_price).abs();
                if dist < min_dist {
                    min_dist = dist;
                    best = Some(fvg);
                }
            }
        }

        best
    }

    /// Tüm havuzları ve seans seviyelerini sıfırlar (Parite veya borsa değişiminde çağrılır).
    pub fn reset(&mut self) {
        self.active_pools.clear();
        self.session_high = None;
        self.session_low = None;
        self.previous_day_high = None;
        self.previous_day_low = None;
        self.last_swept_pool = None;
        self.last_sweep_ms = None;
        self.last_signal = None;
        self.signal_history.clear();
        self.active_fvgs.clear();
        self.next_fvg_id = 0;
        self.pending_sweep_setup = None;
        self.last_confirmed_setup = None;
        self.setup_history.clear();
        self.micro_delta.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_liquidity_cluster_band_tolerance_and_sweep() {
        let mut band = LiquidityClusterBand::new(
            68_000.0,
            10.0, // 10 bps = 68_000 * 0.001 = $68.0
            1_000_000.0,
            LiquidityLevelKind::EqualHighs,
        );

        assert_eq!(band.center_price, 68_000.0);
        assert_eq!(band.min_price, 67_932.0);
        assert_eq!(band.max_price, 68_068.0);
        assert!(band.contains_price(68_020.0));
        assert!(!band.contains_price(68_100.0));

        // Tolerans içi fiyatlar sweep tetiklemez
        assert!(!band.evaluate_sweep(68_050.0, 1_000));
        assert!(!band.is_swept);

        // Max price aşıldığında sweep gerçekleşir!
        assert!(band.evaluate_sweep(68_070.0, 2_000));
        assert!(band.is_swept);
        assert_eq!(band.swept_at_ms, Some(2_000));
    }

    #[test]
    fn test_tjr_engine_session_high_low_and_equal_highs_creation() {
        let mut engine = TjrEngine::new(16);

        // İlk fiyat hareketleri
        engine.on_trade_tick(68_000.0, 10_000.0, 1_000);
        assert_eq!(engine.session_high.unwrap().0, 68_000.0);
        assert_eq!(engine.session_low.unwrap().0, 68_000.0);

        // Yeni zirve
        engine.on_trade_tick(68_500.0, 50_000.0, 2_000);
        assert_eq!(engine.session_high.unwrap().0, 68_500.0);

        // Zirveye yakın 2. dokunuş (yeni zirve yapmadan) -> EQH (Equal Highs) oluşmalı
        engine.on_trade_tick(68_495.0, 80_000.0, 3_000);
        let eqh_pool = engine
            .active_pools
            .iter()
            .find(|p| p.kind == LiquidityLevelKind::EqualHighs);
        assert!(eqh_pool.is_some(), "İkinci temas EQH havuzuna dönüşmeli");
        assert!(eqh_pool.unwrap().touch_count >= 2);
    }

    #[test]
    fn test_nearest_unswept_pools_and_summary_badge() {
        let mut engine = TjrEngine::new(16);
        engine.set_previous_day_levels(69_000.0, 67_000.0);
        engine.on_trade_tick(68_000.0, 100_000.0, 1_000);

        let (above, below) = engine.nearest_unswept_pools(68_000.0);
        assert!(above.is_some());
        assert_eq!(above.unwrap().center_price, 69_000.0);
        assert!(below.is_some());
        assert_eq!(below.unwrap().center_price, 67_000.0);

        let badge = engine.summary_badge(68_000.0);
        assert!(badge.contains("TJR Likidite"));
        assert!(badge.contains("Üst: $69000.00"));
        assert!(badge.contains("Alt: $67000.00"));
    }

    #[test]
    fn test_fortress_pool_updates_notional_without_accumulation() {
        let mut engine = TjrEngine::new(16);
        engine.add_or_update_pool(
            67_500.0,
            10.0,
            500_000.0,
            LiquidityLevelKind::FortressSupport,
        );

        let pool = engine
            .active_pools
            .iter()
            .find(|p| p.kind == LiquidityLevelKind::FortressSupport)
            .unwrap();
        assert_eq!(pool.total_notional_usd, 500_000.0);

        // İkinci güncelleme derinlik boyutu değiştiğinde kümülatif toplamak yerine doğrudan yeni değere eşitlenmeli
        engine.add_or_update_pool(
            67_500.0,
            10.0,
            650_000.0,
            LiquidityLevelKind::FortressSupport,
        );
        let pool = engine
            .active_pools
            .iter()
            .find(|p| p.kind == LiquidityLevelKind::FortressSupport)
            .unwrap();
        assert_eq!(pool.total_notional_usd, 650_000.0);
        assert_eq!(pool.touch_count, 2);
    }

    #[test]
    fn test_active_pools_eviction_when_full() {
        let mut engine = TjrEngine::new(8);
        engine.max_pools = 2;
        engine.add_or_update_pool(60_000.0, 10.0, 10_000.0, LiquidityLevelKind::SessionHigh);
        engine.add_or_update_pool(70_000.0, 10.0, 10_000.0, LiquidityLevelKind::SessionLow);

        // 70_000 havuzuna 2. dokunuş ekle (touch_count = 2)
        engine.add_or_update_pool(70_000.0, 10.0, 10_000.0, LiquidityLevelKind::SessionLow);

        // Kapasite 2 doluyken yeni havuz ekle: touch_count'u 1 olan 60_000 çıkarılmalı, 70_000 ve 80_000 kalmalı
        engine.add_or_update_pool(80_000.0, 10.0, 10_000.0, LiquidityLevelKind::EqualHighs);

        assert_eq!(engine.active_pools.len(), 2);
        assert!(engine.active_pools.iter().any(|p| p.center_price == 70_000.0));
        assert!(engine.active_pools.iter().any(|p| p.center_price == 80_000.0));
        assert!(!engine.active_pools.iter().any(|p| p.center_price == 60_000.0));
    }

    #[test]
    fn test_classify_breakout_vs_sweep_real_breakout() {
        let engine = TjrEngine::new(16);
        let pool = LiquidityClusterBand::new(
            68_000.0,
            10.0,
            100_000.0,
            LiquidityLevelKind::EqualHighs,
        );

        let signal = engine.classify_breakout_vs_sweep(
            &pool,
            68_100.0,
            150_000.0,
            0.75, // Güçlü alıcı OBI
            (80.0, 20.0), // %80 Alıcı CVD
            SpotRegimeKind::TwoSidedConsolidation,
            10.0,
            8.0,
            false,
            1_000,
        );

        assert_eq!(signal.classification, TjrBreakoutClassification::RealBreakout);
        assert_eq!(signal.confidence_score, 85);
        assert!(signal.reason.contains("gerçek kırılım"));
    }

    #[test]
    fn test_classify_breakout_vs_sweep_liquidity_sweep_trap_and_confidence() {
        let mut engine = TjrEngine::new(16);
        let pool = LiquidityClusterBand::new(
            68_000.0,
            10.0,
            500_000.0,
            LiquidityLevelKind::EqualHighs,
        );

        // Seviye aşıldı ancak satıcı duvarı belirdi (OBI = -0.35) ve gizli iceberg satıcı emilimi var
        let signal = engine.classify_breakout_vs_sweep(
            &pool,
            68_070.0,
            250_000.0,
            -0.35,
            (45.0, 55.0),
            SpotRegimeKind::InstitutionalAbsorption { side: Side::Ask },
            12.0,
            8.0,
            true, // Iceberg emilimi aktif
            2_000,
        );

        assert_eq!(signal.classification, TjrBreakoutClassification::LiquiditySweepTrap);
        assert_eq!(signal.direction, Side::Ask); // Short dönüş kurulumu
        assert!(signal.confidence_score >= 80); // Yüksek güven skoru

        engine.record_signal(signal);
        assert!(engine.last_signal.is_some());
        let badge = engine.summary_badge(68_000.0);
        assert!(badge.contains("TUZAK"));
    }

    #[test]
    fn test_classify_breakout_vs_sweep_regime_and_volatility_veto() {
        let engine = TjrEngine::new(16);
        let pool = LiquidityClusterBand::new(
            68_000.0,
            10.0,
            100_000.0,
            LiquidityLevelKind::EqualHighs,
        );

        // 1. Aşırı volatilite vetosu (35 bps >= 3x 8 bps baz)
        let signal_vol = engine.classify_breakout_vs_sweep(
            &pool,
            68_070.0,
            50_000.0,
            -0.20,
            (50.0, 50.0),
            SpotRegimeKind::TwoSidedConsolidation,
            35.0,
            8.0,
            false,
            3_000,
        );
        assert_eq!(signal_vol.classification, TjrBreakoutClassification::VetoedByRegime);
        assert_eq!(signal_vol.confidence_score, 0);

        // 2. Vakum kaskadı (şelale/roket) vetosu
        let signal_cascade = engine.classify_breakout_vs_sweep(
            &pool,
            68_070.0,
            50_000.0,
            -0.20,
            (50.0, 50.0),
            SpotRegimeKind::VacuumCascade { side: Side::Ask },
            12.0,
            8.0,
            false,
            4_000,
        );
        assert_eq!(signal_cascade.classification, TjrBreakoutClassification::VetoedByRegime);
        assert!(signal_cascade.reason.contains("Vakum kaskadı"));
    }

    #[test]
    fn test_fvg_creation_from_market_sweep() {
        let mut engine = TjrEngine::new(16);
        let fvg = engine.on_market_sweep(Side::Bid, 68_000.0, 68_080.0, 150_000.0, 1_000);
        assert!(fvg.is_some());
        let fvg = fvg.unwrap();
        assert_eq!(fvg.low_price, 68_000.0);
        assert_eq!(fvg.high_price, 68_080.0);
        assert_eq!(fvg.consequent_encroachment, 68_040.0);
        assert!(fvg.gap_size_bps() > 10.0);
        assert!(!fvg.is_replenished);
    }

    #[test]
    fn test_fvg_replenishment_and_retest() {
        let mut engine = TjrEngine::new(16);
        engine.on_market_sweep(Side::Bid, 68_000.0, 68_080.0, 100_000.0, 1_000);

        let mut book = OrderBook::new();
        // Piyasa yapıcılar FVG bölgesine yeni alım duvarları örüyor (~$54k)
        book.apply_snapshot(
            1,
            &[(68_020.0, 0.8)],
            &[(68_200.0, 1.0)],
        );

        engine.check_fvg_replenishment(&book, 1_500);
        let active = engine.nearest_active_fvg(68_100.0);
        assert!(active.is_some());
        assert!(active.unwrap().is_replenished);

        // Boşluğa girdi ancak CE (%50, 68_040.0) seviyesine henüz inmedi -> Retest tetiklenmemeli
        let pre_retest = engine.on_price_tick_fvgs(68_060.0, 1_800);
        assert!(pre_retest.is_none());

        // Fiyat CE mıknatısına (68_040.0) doğru geri çekiliyor (Retest)
        let retest = engine.on_price_tick_fvgs(68_040.0, 2_000);
        assert!(retest.is_some());
        assert!(retest.unwrap().is_retested);
    }

    #[test]
    fn test_fvg_abandoned_timeout_after_30s() {
        let mut engine = TjrEngine::new(16);
        engine.on_market_sweep(Side::Bid, 68_000.0, 68_080.0, 100_000.0, 1_000);

        let book = OrderBook::new();
        // 35 saniye sonra (36_000 ms) kontrol edildiğinde ve retest olmadığında abandoned sayılmalı
        engine.check_fvg_replenishment(&book, 36_000);
        assert!(engine.active_fvgs[0].is_abandoned);

        // Terk edilen boşluk retest tetiklememeli
        let retest = engine.on_price_tick_fvgs(68_040.0, 37_000);
        assert!(retest.is_none());
    }

    #[test]
    fn test_micro_delta_tracker_calculation_and_prune() {
        let mut tracker = MicroDeltaTracker::new();
        tracker.on_trade(true, 50_000.0, 1_000);
        tracker.on_trade(true, 30_000.0, 1_500);
        tracker.on_trade(false, 20_000.0, 2_000);

        assert_eq!(tracker.net_delta_usd(2_500), 60_000.0);
        assert_eq!(tracker.buy_ratio_pct(2_500), 80.0);

        // 3 saniyeden eski işlemler budanmalı
        tracker.on_trade(false, 10_000.0, 5_000);
        assert_eq!(tracker.net_delta_usd(5_500), -10_000.0);
        assert_eq!(tracker.buy_ratio_pct(5_500), 0.0);
    }

    #[test]
    fn test_delta_reversal_mss_bullish_sweep_and_long() {
        let mut engine = TjrEngine::new(16);
        // Yukarıda direnç havuzu ekle
        engine.add_or_update_pool(67_500.0, 10.0, 200_000.0, LiquidityLevelKind::EqualHighs);

        // Dip sweep'i arm et (EQL sweep, extreme 66_980.0)
        engine.arm_pending_sweep(
            LiquidityLevelKind::EqualLows,
            67_000.0,
            66_980.0,
            Side::Bid,
            250_000.0,
            85,
            1_000,
        );

        // Alıcı mikro delta akışı besle
        engine.micro_delta.on_trade(true, 40_000.0, 1_500);
        engine.micro_delta.on_trade(true, 30_000.0, 1_800);

        // Fiyat dipten yukarı döndü (67_010.0, +4.4 bps bounce)
        let setup = engine.evaluate_delta_reversal_mss(67_010.0, 8.0, 2_000);
        assert!(setup.is_some());
        let setup = setup.unwrap();
        assert_eq!(setup.direction(), Side::Bid);
        assert!(setup.is_high_rr());
        assert!(setup.r_multiple() >= 2.5);
        assert!(setup.stop_loss() < 66_980.0);
        assert_eq!(setup.target_price(), 67_500.0);

        let badge = engine.summary_badge(67_010.0);
        assert!(badge.contains("TJR MSS"));
        assert!(badge.contains("LONG"));
    }

    #[test]
    fn test_delta_reversal_mss_bearish_sweep_and_short() {
        let mut engine = TjrEngine::new(16);
        // Aşağıda destek havuzu ekle
        engine.add_or_update_pool(68_000.0, 10.0, 200_000.0, LiquidityLevelKind::EqualLows);

        // Tepe sweep'i arm et (EQH sweep, extreme 68_520.0)
        engine.arm_pending_sweep(
            LiquidityLevelKind::EqualHighs,
            68_500.0,
            68_520.0,
            Side::Ask,
            300_000.0,
            90,
            1_000,
        );

        // Satıcı mikro delta akışı besle
        engine.micro_delta.on_trade(false, 50_000.0, 1_500);
        engine.micro_delta.on_trade(false, 30_000.0, 1_800);

        // Fiyat tepeden aşağı döndü (68_490.0, -4.3 bps drop)
        let setup = engine.evaluate_delta_reversal_mss(68_490.0, 8.0, 2_000);
        assert!(setup.is_some());
        let setup = setup.unwrap();
        assert_eq!(setup.direction(), Side::Ask);
        assert!(setup.is_high_rr());
        assert!(setup.r_multiple() >= 2.5);
        assert!(setup.stop_loss() > 68_520.0);
        assert_eq!(setup.target_price(), 68_000.0);
    }

    #[test]
    fn test_cross_venue_local_noise_veto() {
        let mut engine = TjrEngine::new(16);
        let mut lead_lag = LeadLagRadar::new();

        let pool = LiquidityClusterBand::new(
            68_000.0,
            10.0,
            200_000.0,
            LiquidityLevelKind::EqualHighs,
        );

        // Binance 68,070'te tepeyi deldi
        lead_lag.on_quote(Exchange::Binance, 68_069.0, 68_071.0, 1_000, 1_000);
        // Bybit ve OKX ise 67,920 seviyesinde bekliyor (68,000 havuzuna hiç ulaşmadı!)
        lead_lag.on_quote(Exchange::Bybit, 67_919.0, 67_921.0, 1_050, 1_050);
        lead_lag.on_quote(Exchange::Okx, 67_918.0, 67_922.0, 1_080, 1_080);

        let signal = engine.classify_breakout_vs_sweep_cross_venue(
            &pool,
            68_070.0,
            100_000.0,
            -0.30,
            (40.0, 60.0),
            SpotRegimeKind::TwoSidedConsolidation,
            10.0,
            8.0,
            false,
            Exchange::Binance,
            Some(&lead_lag),
            1_100,
        );

        assert_eq!(
            signal.classification,
            TjrBreakoutClassification::LocalVenueNoiseVeto
        );
        assert!(signal.reason.contains("Lokal Borsa Gürültüsü"));

        engine.record_signal(signal);
        let tl_state = engine.traffic_light_state(1_100);
        match tl_state {
            TjrTrafficLightState::TrapVeto { classification, .. } => {
                assert_eq!(classification, TjrBreakoutClassification::LocalVenueNoiseVeto);
            }
            _ => panic!("Lokal gürültü durumunda TrapVeto bekleniyordu!"),
        }
    }

    #[test]
    fn test_cross_venue_leader_impulse_veto() {
        let mut engine = TjrEngine::new(16);
        let mut lead_lag = LeadLagRadar::new();

        let pool = LiquidityClusterBand::new(
            68_000.0,
            10.0,
            200_000.0,
            LiquidityLevelKind::EqualHighs,
        );

        // Binance ve Bybit seviyeyi deldi
        lead_lag.on_quote(Exchange::Binance, 68_069.0, 68_071.0, 1_000, 1_000);
        lead_lag.on_quote(Exchange::Bybit, 68_068.0, 68_070.0, 1_020, 1_020);

        // OKX veya Coinbase fiyatı yukarı taşıyan öncü lider ve yukarı doğru agresif impuls üretiyor
        lead_lag.on_quote(Exchange::Okx, 68_075.0, 68_078.0, 950, 950);
        lead_lag.on_quote(Exchange::Okx, 68_085.0, 68_089.0, 1_000, 1_000); // last_impulse_dir = 1 (yukarı)

        let signal = engine.classify_breakout_vs_sweep_cross_venue(
            &pool,
            68_070.0,
            100_000.0,
            -0.30,
            (40.0, 60.0),
            SpotRegimeKind::TwoSidedConsolidation,
            10.0,
            8.0,
            false,
            Exchange::Binance,
            Some(&lead_lag),
            1_050,
        );

        assert_eq!(
            signal.classification,
            TjrBreakoutClassification::LeaderImpulseVeto
        );
        assert!(signal.reason.contains("Lider borsa"));

        engine.record_signal(signal);
        let tl_state = engine.traffic_light_state(1_050);
        match tl_state {
            TjrTrafficLightState::TrapVeto { classification, .. } => {
                assert_eq!(classification, TjrBreakoutClassification::LeaderImpulseVeto);
            }
            _ => panic!("Lider impuls durumunda TrapVeto bekleniyordu!"),
        }
    }

    #[test]
    fn test_cross_venue_confirmed_consensus_allows_sweep_trap() {
        let engine = TjrEngine::new(16);
        let mut lead_lag = LeadLagRadar::new();

        let pool = LiquidityClusterBand::new(
            68_000.0,
            10.0,
            300_000.0,
            LiquidityLevelKind::EqualHighs,
        );

        // Binance, Bybit ve OKX hepsi 68,000 bölgesine ulaştı
        lead_lag.on_quote(Exchange::Binance, 68_065.0, 68_070.0, 1_000, 1_000);
        lead_lag.on_quote(Exchange::Bybit, 68_060.0, 68_065.0, 1_020, 1_020);
        lead_lag.on_quote(Exchange::Okx, 68_062.0, 68_066.0, 1_010, 1_010);

        // Satıcı absorpsiyonu (OBI dönüşü: -0.35)
        let signal = engine.classify_breakout_vs_sweep_cross_venue(
            &pool,
            68_070.0,
            200_000.0,
            -0.35,
            (45.0, 55.0),
            SpotRegimeKind::InstitutionalAbsorption { side: Side::Ask },
            10.0,
            8.0,
            true, // Iceberg emilimi
            Exchange::Binance,
            Some(&lead_lag),
            1_050,
        );

        assert_eq!(
            signal.classification,
            TjrBreakoutClassification::LiquiditySweepTrap
        );
        assert!(signal.confidence_score >= 85);
    }

    #[test]
    fn test_cross_venue_timestamp_alignment_ntp_drift_and_basis_spread_normalization() {
        let validator = CrossVenueSweepValidator::new();
        let mut lead_lag = LeadLagRadar::new();

        let pool = LiquidityClusterBand::new(
            67_000.0,
            10.0,
            250_000.0,
            LiquidityLevelKind::SessionLow,
        );

        // 1. Durum: Faz 36.1 - NTP Drift & Ağ Ping Jitter'ı Hizalaması
        // Binance (Aktif borsa): matching_engine_ms = 10_000, local_recv = 10_020 (20ms ping)
        lead_lag.on_quote(Exchange::Binance, 66_980.0, 66_982.0, 10_000, 10_020);

        // Bybit: matching_engine_ms = 10_015 (borsa sunucusunda sadece 15ms sonra gerçekleşti, eşzamanlı!)
        // Ancak Tokyo sunucusundan ağ ping jitter'ı nedeniyle yerel makineye 10_265 ms'de ulaştı (+250ms ağ gecikmesi!)
        lead_lag.on_quote(Exchange::Bybit, 66_981.0, 66_983.0, 10_015, 10_265);

        // Coinbase: Faz 36.2 - Baz Fiyat Makası (Basis) Farkı
        // ABD spot piyasasında Coinbase yapısal olarak +$30 daha yüksek fiyattan işlem görmektedir (Mid = 67,030.0)
        // Coinbase de kendi dibini süpürerek 67,020'ye inmiştir.
        // Mutlak dolar olarak 67,020 > 67,000 olduğu için eski mantık bunu veto ederdi;
        // ancak Baz Normalizasyonu ile 30$ düşüldüğünde normalize fiyat 66,990 <= 67,067 olur!
        lead_lag.on_quote(Exchange::Coinbase, 67_019.0, 67_021.0, 10_010, 10_130);

        // Çapraz borsa doğrulaması çalıştırılır
        let result = validator.validate_sweep(
            Exchange::Binance,
            &pool,
            &lead_lag,
            10_000,
        );

        match result {
            CrossVenueValidationResult::Confirmed { consensus_count, confirming_venues } => {
                assert_eq!(consensus_count, 3, "Tüm borsalar (Binance, Bybit, Coinbase) teyit etmeli!");
                assert!(confirming_venues.contains(&Exchange::Binance));
                assert!(confirming_venues.contains(&Exchange::Bybit), "Bybit ping gecikmesine rağmen matching engine ts ile onaylanmalı");
                assert!(confirming_venues.contains(&Exchange::Coinbase), "Coinbase +$30 baz farkına rağmen normalize edilerek onaylanmalı");
            }
            CrossVenueValidationResult::LocalVenueNoiseVeto { reason, .. } => {
                panic!("Haksız yere Lokal Gürültü Vetosu verildi! Hata: {}", reason);
            }
            CrossVenueValidationResult::LeaderImpulseVeto { reason, .. } => {
                panic!("Haksız yere Lider İmpuls Vetosu verildi! Hata: {}", reason);
            }
        }
    }
}
