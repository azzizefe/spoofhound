use crate::{detector::Side, orderbook::LiquidityClusters};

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

        format!(
            "🏛️ TJR Likidite: {} Havuz │ {} │ {}",
            unswept_count, above_str, below_str
        )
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
}
