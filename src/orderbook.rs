use std::cmp::Ordering;
use std::collections::BTreeMap;

use anyhow::{bail, Result};

/// Bellek şişmesini önlemek için her bir yönde (Bid / Ask) tutulacak maksimum fiyat kademesi sayısı.
const MAX_BOOK_DEPTH: usize = 2_000;

/// Miktar karşılaştırmalarında sıfır kabul edilecek alt sınır.
const QTY_EPSILON: f64 = 1e-12;

/// OBI değerinin YÜKSELİŞ veya DÜŞÜŞ olarak etiketlenmesi için varsayılan mutlak eşik.
pub const DEFAULT_OBI_BIAS_THRESHOLD: f64 = 0.20;

/// `f64` fiyat anahtarlarını `BTreeMap` içinde deterministik olarak sıralı tutmak için sarmalayıcı tip.
///
/// `-0.0` değerini `+0.0`'a normalize eder ve `PartialEq` ile `Ord` uygulamalarını
/// `f64::total_cmp` üzerinden tutarlı hale getirir.
#[derive(Debug, Clone, Copy)]
pub struct OrderedPrice(pub f64);

impl OrderedPrice {
    #[inline]
    pub fn new(price: f64) -> Self {
        let normalized = if price == 0.0 { 0.0 } else { price };
        Self(normalized)
    }
}

impl PartialEq for OrderedPrice {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for OrderedPrice {}

impl PartialOrd for OrderedPrice {
    #[inline]
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for OrderedPrice {
    #[inline]
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.total_cmp(&other.0)
    }
}

/// Emir defteri kademesinin yönü (Alış veya Satış).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BookSide {
    Bid,
    Ask,
}

/// Bir delta güncellemesi sonucunda tek bir fiyat kademesinde meydana gelen değişim.
/// Faz 4'teki IDS Anomali Dedektörü (Spoofing / Iceberg) tarafından doğrudan kullanılır.
#[derive(Debug, Clone, PartialEq)]
pub struct LevelChange {
    pub side: BookSide,
    pub price: f64,
    pub previous_qty: f64,
    pub new_qty: f64,
}

/// Tek bir fiyat kademesindeki görünür derinlik ve balina duvarı bilgisi.
#[derive(Debug, Clone, PartialEq)]
pub struct PriceLevel {
    pub price: f64,
    pub quantity: f64,
    pub notional_usd: f64,
    pub is_whale_wall: bool,
}

/// Emir Defteri Dengesizliği (OBI) piyasa yönü.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarketBias {
    Bullish,
    Bearish,
    Neutral,
}

impl MarketBias {
    /// OBI skoruna (`[-1.0, +1.0]`) göre piyasa yönünü belirler.
    pub fn from_obi(obi: f64) -> Self {
        if obi >= DEFAULT_OBI_BIAS_THRESHOLD {
            MarketBias::Bullish
        } else if obi <= -DEFAULT_OBI_BIAS_THRESHOLD {
            MarketBias::Bearish
        } else {
            MarketBias::Neutral
        }
    }

    /// TUI üst çubuğunda gösterilecek Türkçe yön etiketini döndürür.
    pub fn label_tr(&self) -> &'static str {
        match self {
            MarketBias::Bullish => "YÜKSELİŞ",
            MarketBias::Bearish => "DÜŞÜŞ",
            MarketBias::Neutral => "NÖTR",
        }
    }
}

/// Gerçek zamanlı Kümülatif Hacim Deltası (CVD) ve 60 saniyelik agresif emir akışı durumu.
#[derive(Debug, Clone, PartialEq)]
pub struct CvdTracker {
    /// Kümülatif piyasa alım ve satım farkı (Dolar cinsinden):
    /// CVD = Sum(Market Buy USD) - Sum(Market Sell USD)
    pub cumulative_usd: f64,
    /// Kümülatif piyasa alım miktarı (USD)
    pub total_buy_usd: f64,
    /// Kümülatif piyasa satım miktarı (USD)
    pub total_sell_usd: f64,
    /// Son 60 saniyelik kayan penceredeki işlemler: `(timestamp_ms, is_buy, notional_usd)`
    recent_trades: std::collections::VecDeque<(u64, bool, f64)>,
}

impl Default for CvdTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl CvdTracker {
    pub fn new() -> Self {
        Self {
            cumulative_usd: 0.0,
            total_buy_usd: 0.0,
            total_sell_usd: 0.0,
            recent_trades: std::collections::VecDeque::with_capacity(1_000),
        }
    }

    /// Yeni bir agresif piyasa işlemini (`Trade`) işler ve CVD'yi günceller.
    ///
    /// - `is_buyer_maker == false`: Agresif Piyasa Alıcısı (Taker Buy) -> Delta `+notional`
    /// - `is_buyer_maker == true`: Agresif Piyasa Satıcısı (Taker Sell) -> Delta `-notional`
    pub fn on_trade(&mut self, notional_usd: f64, is_buyer_maker: bool, timestamp_ms: u64) {
        if !notional_usd.is_finite() || notional_usd <= 0.0 {
            return;
        }

        let is_taker_buy = !is_buyer_maker;
        if is_taker_buy {
            self.cumulative_usd += notional_usd;
            self.total_buy_usd += notional_usd;
        } else {
            self.cumulative_usd -= notional_usd;
            self.total_sell_usd += notional_usd;
        }

        self.recent_trades.push_back((timestamp_ms, is_taker_buy, notional_usd));
        self.prune_stale(timestamp_ms);
    }

    /// 60 saniyeden eski işlemleri kayan pencereden temizler.
    pub fn prune_stale(&mut self, now_ms: u64) {
        let cutoff = now_ms.saturating_sub(60_000);
        while let Some(&(ts, _, _)) = self.recent_trades.front() {
            if ts < cutoff {
                self.recent_trades.pop_front();
            } else {
                break;
            }
        }
    }

    /// Son 60 saniyedeki alıcı ve satıcı hacim oranını (`(buyer_pct, seller_pct)`) döndürür.
    /// Eğer işlem yoksa varsayılan `(50.0, 50.0)` döner.
    pub fn rolling_60s_ratio(&self, now_ms: u64) -> (f64, f64) {
        let cutoff = now_ms.saturating_sub(60_000);
        let mut buy_sum = 0.0;
        let mut sell_sum = 0.0;

        for &(ts, is_buy, notional) in &self.recent_trades {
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
            (50.0, 50.0)
        } else {
            let buy_pct = (buy_sum / total) * 100.0;
            let sell_pct = 100.0 - buy_pct;
            (buy_pct, sell_pct)
        }
    }

    /// CVD sayacını ve kayan pencereyi sıfırlar (`[d]` kısayolu için).
    pub fn reset(&mut self) {
        self.cumulative_usd = 0.0;
        self.total_buy_usd = 0.0;
        self.total_sell_usd = 0.0;
        self.recent_trades.clear();
    }

    /// TUI üzerinde gösterilecek özet metni üretir (örn. `+$1.4M (%68 Alıcı)` veya `-$450k (%38 Alıcı)`).
    pub fn formatted_summary(&self, now_ms: u64) -> String {
        let (buy_pct, _) = self.rolling_60s_ratio(now_ms);
        let abs_val = self.cumulative_usd.abs();
        let sign = if self.cumulative_usd >= 0.0 { "+" } else { "-" };

        let val_str = if abs_val >= 1_000_000.0 {
            format!("{sign}${:.1}M", abs_val / 1_000_000.0)
        } else if abs_val >= 1_000.0 {
            format!("{sign}${:.0}k", abs_val / 1_000.0)
        } else {
            format!("{sign}${:.0}", abs_val)
        };

        format!("{val_str} ({:.0}% Alıcı)", buy_pct)
    }
}

/// Faz 23: Isınma korumalı (Warm-Up Gated) Rolling VWAP ve ±1σ / ±2σ standart sapma bantları özeti.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VwapBandsSnapshot {
    /// Hacim Ağırlıklı Ortalama Fiyat (VWAP)
    pub vwap: f64,
    /// Hacim ağırlıklı standart sapma (σ)
    pub sigma: f64,
    /// +1σ üst bant (`vwap + sigma`)
    pub upper_1sigma: f64,
    /// -1σ alt bant (`vwap - sigma`)
    pub lower_1sigma: f64,
    /// +2σ ekstrem üst mıknatıs bandı (`vwap + 2 * sigma`)
    pub upper_2sigma: f64,
    /// -2σ ekstrem alt mıknatıs bandı (`vwap - 2 * sigma`)
    pub lower_2sigma: f64,
    /// Minimum örneklem (`>= 8`) ve minimum süre (`>= 15s`) ısınma şartının tamamlanıp tamamlanmadığı
    pub is_warmed_up: bool,
    /// Penceredeki işlem örneklem sayısı
    pub sample_count: usize,
    /// Seans içi referans tepe (`Session High`)
    pub session_high: Option<f64>,
    /// Seans içi referans dip (`Session Low`)
    pub session_low: Option<f64>,
}

/// Faz 23: Seans İçi Tepe/Dip (`15dk / 1s` Likidite Havuzu) ve Isınma Korumalı Rolling VWAP Takipçisi.
#[derive(Debug, Clone)]
pub struct SessionVwapTracker {
    /// `(timestamp_ms, price, quantity)` halkası
    samples: std::collections::VecDeque<(u64, f64, f64)>,
    /// Son kırılımdan önceki oturmuş seans tepesi (`prior_session_high`)
    pub prior_session_high: Option<f64>,
    /// Son kırılımdan önceki oturmuş seans dibi (`prior_session_low`)
    pub prior_session_low: Option<f64>,
    /// Güncel mutlak seans tepesi
    pub current_session_high: Option<f64>,
    /// Güncel mutlak seans dibi
    pub current_session_low: Option<f64>,
}

impl Default for SessionVwapTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl SessionVwapTracker {
    /// Kayan seans penceresi süresi (15 dakika = `900_000 ms`).
    pub const SESSION_WINDOW_MS: u64 = 900_000;
    /// Bellek sınırı için maksimum işlem örneklemi.
    pub const MAX_SAMPLES: usize = 2_048;
    /// Sahte ilk-dakika VWAP yanılsamasını önleyen minimum işlem sayısı eşiği.
    pub const MIN_WARMUP_SAMPLES: usize = 8;
    /// Sahte ilk-dakika VWAP yanılsamasını önleyen minimum süre eşiği (`15_000 ms` = 15s).
    pub const MIN_WARMUP_DURATION_MS: u64 = 15_000;

    pub fn new() -> Self {
        Self {
            samples: std::collections::VecDeque::with_capacity(512),
            prior_session_high: None,
            prior_session_low: None,
            current_session_high: None,
            current_session_low: None,
        }
    }

    /// Parite değişiminde veya sıfırlamada tüm VWAP ve seans tepe/dip verilerini temizler.
    pub fn reset(&mut self) {
        self.samples.clear();
        self.prior_session_high = None;
        self.prior_session_low = None;
        self.current_session_high = None;
        self.current_session_low = None;
    }

    /// Yeni bir işlemi (`price`, `quantity`, `timestamp_ms`) seans penceresine ekler.
    pub fn on_trade(&mut self, price: f64, quantity: f64, timestamp_ms: u64) {
        if !price.is_finite() || price <= 0.0 || !quantity.is_finite() || quantity <= 0.0 {
            return;
        }

        // Eğer yeterli geçmiş örneklem biriktiyse, yeni işlem tepe/dibi delmeden önceki
        // referans seviyeyi `prior_session_high / prior_session_low` olarak koru
        if self.samples.len() >= 3 {
            if let Some(cur_high) = self.current_session_high {
                if price > cur_high && self.prior_session_high.is_none() {
                    self.prior_session_high = Some(cur_high);
                }
            }
            if let Some(cur_low) = self.current_session_low {
                if price < cur_low && self.prior_session_low.is_none() {
                    self.prior_session_low = Some(cur_low);
                }
            }
        }

        self.current_session_high = Some(
            self.current_session_high
                .map_or(price, |h| h.max(price)),
        );
        self.current_session_low = Some(
            self.current_session_low
                .map_or(price, |l| l.min(price)),
        );

        if self.samples.len() >= Self::MAX_SAMPLES {
            self.samples.pop_front();
        }
        self.samples.push_back((timestamp_ms, price, quantity));
        self.prune_stale(timestamp_ms);
    }

    /// 15 dakikadan eski örnekleri temizler.
    pub fn prune_stale(&mut self, now_ms: u64) {
        let cutoff = now_ms.saturating_sub(Self::SESSION_WINDOW_MS);
        while let Some(&(ts, _, _)) = self.samples.front() {
            if ts < cutoff {
                self.samples.pop_front();
            } else {
                break;
            }
        }
    }

    /// VWAP'ın güvenilir olması için minimum örneklem (`>= 8`) ve minimum süre (`>= 15s`)
    /// ısınma (Warm-Up) şartını doldurup doldurmadığını döndürür.
    pub fn is_warmed_up(&self, now_ms: u64) -> bool {
        if self.samples.len() < Self::MIN_WARMUP_SAMPLES {
            return false;
        }
        let Some(&(first_ts, _, _)) = self.samples.front() else {
            return false;
        };
        let last_ts = self.samples.back().map(|&(ts, _, _)| ts).unwrap_or(first_ts);
        let ref_ts = if now_ms > 0 { now_ms.max(last_ts) } else { last_ts };
        ref_ts.saturating_sub(first_ts) >= Self::MIN_WARMUP_DURATION_MS
    }

    /// Güncel Rolling VWAP ve ±1σ, ±2σ standart sapma bantlarını hesaplar.
    pub fn snapshot(&self, now_ms: u64) -> Option<VwapBandsSnapshot> {
        if self.samples.is_empty() {
            return None;
        }
        let mut total_pv = 0.0;
        let mut total_v = 0.0;

        for &(_, p, q) in &self.samples {
            total_pv += p * q;
            total_v += q;
        }
        if total_v <= 1e-9 {
            return None;
        }

        let vwap = total_pv / total_v;
        let mut weighted_var_sum = 0.0;
        for &(_, p, q) in &self.samples {
            let diff = p - vwap;
            weighted_var_sum += q * diff * diff;
        }
        let sigma = (weighted_var_sum / total_v).sqrt().max(vwap * 0.0002);
        let is_warmed_up = self.is_warmed_up(now_ms);

        Some(VwapBandsSnapshot {
            vwap,
            sigma,
            upper_1sigma: vwap + sigma,
            lower_1sigma: vwap - sigma,
            upper_2sigma: vwap + 2.0 * sigma,
            lower_2sigma: vwap - 2.0 * sigma,
            is_warmed_up,
            sample_count: self.samples.len(),
            session_high: self.current_session_high,
            session_low: self.current_session_low,
        })
    }
}

/// Hesaplanan anlık OBI metrik özeti.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ObiSnapshot {
    pub bid_volume: f64,
    pub ask_volume: f64,
    pub obi: f64,
    pub bias: MarketBias,
}

/// Tahtadaki en güçlü kurumsal likidite kalesi (Destek veya Direnç duvarı).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiquidityFortress {
    /// Kalenin bulunduğu fiyat kademesi
    pub price: f64,
    /// Kademede bekleyen miktar
    pub quantity: f64,
    /// Dolar ($) cinsinden toplam büyüklük
    pub notional_usd: f64,
    /// Anlık orta fiyata göre yüzdesel uzaklık: `((fiyat - mid_price) / mid_price) * 100.0`
    pub distance_pct: f64,
}

/// Tahtadaki en güçlü alış (Destek) ve satış (Direnç) kaleleri özeti.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LiquidityClusters {
    /// En güçlü alış duvarı (Destek Kalesi)
    pub support: Option<LiquidityFortress>,
    /// En güçlü satış duvarı (Direnç Kalesi)
    pub resistance: Option<LiquidityFortress>,
}

/// Yerel Seviye 2 (L2) Emir Defteri durumu, OBI ve CVD hesaplama motoru.
#[derive(Debug, Default, Clone)]
pub struct OrderBook {
    pub last_update_id: u64,
    pub is_synced: bool,
    has_applied_delta_since_snapshot: bool,
    pub bids: BTreeMap<OrderedPrice, f64>,
    pub asks: BTreeMap<OrderedPrice, f64>,
    /// Kümülatif Hacim Deltası takipçisi
    pub cvd: CvdTracker,
    /// Faz 23: Seans İçi Tepe/Dip ve Isınma Korumalı Rolling VWAP (±2σ) takipçisi
    pub session_vwap: SessionVwapTracker,
}

impl OrderBook {
    pub fn new() -> Self {
        Self::default()
    }

    /// Emir defterini tamamen sıfırlar (parite değişimi veya yeniden senkronizasyon durumunda).
    pub fn clear(&mut self) {
        self.last_update_id = 0;
        self.is_synced = false;
        self.has_applied_delta_since_snapshot = false;
        self.bids.clear();
        self.asks.clear();
        self.cvd.reset();
        self.session_vwap.reset();
    }

    /// REST API'den alınan başlangıç L2 Snapshot verisini emir defterine uygular.
    pub fn apply_snapshot(
        &mut self,
        last_update_id: u64,
        bids: &[(f64, f64)],
        asks: &[(f64, f64)],
    ) {
        self.clear();
        self.last_update_id = last_update_id;
        self.is_synced = true;

        for &(price, qty) in bids {
            if Self::is_valid_price(price) && qty > QTY_EPSILON && qty.is_finite() {
                self.bids.insert(OrderedPrice::new(price), qty);
            }
        }

        for &(price, qty) in asks {
            if Self::is_valid_price(price) && qty > QTY_EPSILON && qty.is_finite() {
                self.asks.insert(OrderedPrice::new(price), qty);
            }
        }

        self.prune_depth();
    }

    /// 100ms WebSocket L2 Delta güncellemesini emir defterine uygular ve değişen kademeleri döndürür.
    ///
    /// - Miktar `0.0` (veya `<= QTY_EPSILON`) ise ilgili fiyat kademesini siler.
    /// - Sıra numarası boşluğu (`sequence gap`) tespit edilirse `is_synced = false` yapar ve `Err` döndürür.
    pub fn apply_delta(
        &mut self,
        first_update_id: u64,
        final_update_id: u64,
        bids: &[(f64, f64)],
        asks: &[(f64, f64)],
    ) -> Result<Vec<LevelChange>> {
        if !self.is_synced {
            bail!("Emir defteri henüz senkronize değil (Snapshot bekleniyor)");
        }

        // Snapshot veya önceki deltadan daha eski paketleri yoksay
        if final_update_id <= self.last_update_id {
            return Ok(Vec::new());
        }

        let expected_next_id = self.last_update_id.saturating_add(1);
        if !self.has_applied_delta_since_snapshot {
            if first_update_id > expected_next_id || final_update_id < expected_next_id {
                self.is_synced = false;
                bail!(
                    "Snapshot sonrası ilk deltada sıra boşluğu: U={}..u={}, beklenen={}",
                    first_update_id,
                    final_update_id,
                    expected_next_id
                );
            }
            self.has_applied_delta_since_snapshot = true;
        } else if first_update_id > expected_next_id {
            self.is_synced = false;
            bail!(
                "Canlı L2 delta akışında sıra boşluğu (sequence gap): gelen U={}, beklenen <= {}",
                first_update_id,
                expected_next_id
            );
        }

        let mut changes = Vec::with_capacity(bids.len() + asks.len());

        for &(price, new_qty) in bids {
            if !Self::is_valid_price(price) || !new_qty.is_finite() || new_qty < 0.0 {
                continue;
            }
            let key = OrderedPrice::new(price);
            let previous_qty = if new_qty <= QTY_EPSILON {
                self.bids.remove(&key).unwrap_or(0.0)
            } else {
                self.bids.insert(key, new_qty).unwrap_or(0.0)
            };

            if (previous_qty - new_qty).abs() > QTY_EPSILON {
                changes.push(LevelChange {
                    side: BookSide::Bid,
                    price,
                    previous_qty,
                    new_qty: if new_qty <= QTY_EPSILON { 0.0 } else { new_qty },
                });
            }
        }

        for &(price, new_qty) in asks {
            if !Self::is_valid_price(price) || !new_qty.is_finite() || new_qty < 0.0 {
                continue;
            }
            let key = OrderedPrice::new(price);
            let previous_qty = if new_qty <= QTY_EPSILON {
                self.asks.remove(&key).unwrap_or(0.0)
            } else {
                self.asks.insert(key, new_qty).unwrap_or(0.0)
            };

            if (previous_qty - new_qty).abs() > QTY_EPSILON {
                changes.push(LevelChange {
                    side: BookSide::Ask,
                    price,
                    previous_qty,
                    new_qty: if new_qty <= QTY_EPSILON { 0.0 } else { new_qty },
                });
            }
        }

        self.last_update_id = final_update_id;
        self.prune_depth();

        Ok(changes)
    }

    /// Belirli bir fiyat kademesindeki anlık görünür miktarı döndürür.
    pub fn visible_quantity(&self, side: BookSide, price: f64) -> f64 {
        let key = OrderedPrice::new(price);
        match side {
            BookSide::Bid => self.bids.get(&key).copied().unwrap_or(0.0),
            BookSide::Ask => self.asks.get(&key).copied().unwrap_or(0.0),
        }
    }

    /// En iyi alış (Best Bid — en yüksek alış fiyatı ve miktarı) kademesini döndürür.
    pub fn best_bid(&self) -> Option<(f64, f64)> {
        self.bids.iter().next_back().map(|(k, &q)| (k.0, q))
    }

    /// En iyi satış (Best Ask — en düşük satış fiyatı ve miktarı) kademesini döndürür.
    pub fn best_ask(&self) -> Option<(f64, f64)> {
        self.asks.iter().next().map(|(k, &q)| (k.0, q))
    }

    /// Anlık Makas (`En İyi Ask - En İyi Bid`) değerini hesaplar.
    pub fn spread(&self) -> Option<f64> {
        let (bid_price, _) = self.best_bid()?;
        let (ask_price, _) = self.best_ask()?;
        Some(ask_price - bid_price)
    }

    /// Anlık orta fiyatı (`(En İyi Ask + En İyi Bid) / 2`) hesaplar.
    pub fn mid_price(&self) -> Option<f64> {
        let (bid_price, _) = self.best_bid()?;
        let (ask_price, _) = self.best_ask()?;
        Some((ask_price + bid_price) * 0.5)
    }

    /// Kuant Seviyesi Adaptif Balina Eşiği Hesaplayıcı:
    ///
    /// İlk `depth` kademenin ortalama USD derinliğini hesaplar ve `target_usd_base`
    /// taban eşiğini tahtanın likidite profiline göre dinamik olarak dengeler:
    ///
    /// $$\text{Effective Threshold} = \max\left(\text{target\_usd\_base}, 3.5 \times \text{AvgLevelUSD}\right)$$
    ///
    /// Bu formül sayesinde tahta sığken kullanıcı tanımlı taban eşik korunur; tahta çok yoğunlaştığında
    /// ise normal kademelerin yanlışlıkla balina gibi algılanması engellenir.
    pub fn calculate_dynamic_whale_threshold(&self, depth: usize, target_usd_base: f64) -> f64 {
        let effective_depth = depth.clamp(1, 20);
        let mut total_notional = 0.0;
        let mut count = 0;

        for (k, &qty) in self.bids.iter().rev().take(effective_depth) {
            total_notional += k.0 * qty;
            count += 1;
        }

        for (k, &qty) in self.asks.iter().take(effective_depth) {
            total_notional += k.0 * qty;
            count += 1;
        }

        if count == 0 {
            return target_usd_base;
        }

        let avg_level_usd = total_notional / count as f64;
        let depth_scaled_usd = avg_level_usd * 3.5;

        // Hem taban hedefi hem de kademe ortalamasının 3.5 katını dikkate alarak kuant eşiği belirle
        target_usd_base.max(depth_scaled_usd).max(10_000.0)
    }

    /// Verilen USD balina eşiğini o anki orta fiyata bölerek tahmini adet cinsinden karşılığını döndürür.
    pub fn estimate_whale_qty(&self, whale_threshold_usd: f64) -> Option<f64> {
        let mid = self.mid_price()?;
        if mid > 0.0 {
            Some(whale_threshold_usd / mid)
        } else {
            None
        }
    }

    /// En iyi `depth` adet alış (Bid) kademesini en yüksek fiyattan aşağı doğru sıralı döndürür.
    /// `whale_threshold_usd` değerini aşan kademeleri `is_whale_wall = true` (`⚠️`) olarak işaretler.
    pub fn top_bids(&self, depth: usize, whale_threshold_usd: f64) -> Vec<PriceLevel> {
        self.bids
            .iter()
            .rev()
            .take(depth)
            .map(|(k, &quantity)| {
                let price = k.0;
                let notional_usd = price * quantity;
                PriceLevel {
                    price,
                    quantity,
                    notional_usd,
                    is_whale_wall: notional_usd >= whale_threshold_usd,
                }
            })
            .collect()
    }

    /// En iyi `depth` adet satış (Ask) kademesini en düşük fiyattan yukarı doğru sıralı döndürür.
    /// `whale_threshold_usd` değerini aşan kademeleri `is_whale_wall = true` (`⚠️`) olarak işaretler.
    pub fn top_asks(&self, depth: usize, whale_threshold_usd: f64) -> Vec<PriceLevel> {
        self.asks
            .iter()
            .take(depth)
            .map(|(k, &quantity)| {
                let price = k.0;
                let notional_usd = price * quantity;
                PriceLevel {
                    price,
                    quantity,
                    notional_usd,
                    is_whale_wall: notional_usd >= whale_threshold_usd,
                }
            })
            .collect()
    }

    /// Tahtadaki en yüksek likidite yoğunlaşmasına sahip **En Güçlü Alış Duvarı (Destek Kalesi)**
    /// ve **En Güçlü Satış Duvarını (Direnç Kalesi)** tespit eder.
    ///
    /// İlk `search_depth` kademe (varsayılan: 50) taranarak Dolar ($) notional büyüklüğü en tepe olan
    /// seviyeler belirlenir ve anlık orta fiyata göre yüzdesel uzaklıkları hesaplanır.
    pub fn find_liquidity_fortresses(&self, search_depth: usize) -> LiquidityClusters {
        let mid = match self.mid_price() {
            Some(m) if m > 0.0 => m,
            _ => return LiquidityClusters::default(),
        };

        let depth = search_depth.clamp(5, 200);

        // Destek Kalesi: Bids içerisindeki en yüksek notional USD kademesi
        let support = self
            .bids
            .iter()
            .rev()
            .take(depth)
            .map(|(k, &qty)| {
                let price = k.0;
                let notional = price * qty;
                (price, qty, notional)
            })
            .max_by(|a, b| a.2.total_cmp(&b.2))
            .map(|(price, quantity, notional_usd)| {
                let distance_pct = ((price - mid) / mid) * 100.0;
                LiquidityFortress {
                    price,
                    quantity,
                    notional_usd,
                    distance_pct,
                }
            });

        // Direnç Kalesi: Asks içerisindeki en yüksek notional USD kademesi
        let resistance = self
            .asks
            .iter()
            .take(depth)
            .map(|(k, &qty)| {
                let price = k.0;
                let notional = price * qty;
                (price, qty, notional)
            })
            .max_by(|a, b| a.2.total_cmp(&b.2))
            .map(|(price, quantity, notional_usd)| {
                let distance_pct = ((price - mid) / mid) * 100.0;
                LiquidityFortress {
                    price,
                    quantity,
                    notional_usd,
                    distance_pct,
                }
            });

        LiquidityClusters {
            support,
            resistance,
        }
    }

    /// İlk `depth` fiyat kademesindeki Alış ve Satış hacmine göre
    /// **Emir Defteri Dengesizliği (OBI)** oranını hesaplar:
    ///
    /// $$\text{OBI} = \frac{V_{\text{bid}} - V_{\text{ask}}}{V_{\text{bid}} + V_{\text{ask}}} \in [-1.0, +1.0]$$
    pub fn calculate_obi(&self, depth: usize) -> f64 {
        self.obi_snapshot(depth).obi
    }

    /// İlk `depth` kademe için toplam alış hacmi, satış hacmi, OBI skoru ve piyasa yönünü (`MarketBias`) döndürür.
    pub fn obi_snapshot(&self, depth: usize) -> ObiSnapshot {
        if depth == 0 {
            return ObiSnapshot {
                bid_volume: 0.0,
                ask_volume: 0.0,
                obi: 0.0,
                bias: MarketBias::Neutral,
            };
        }

        let bid_volume: f64 = self.bids.iter().rev().take(depth).map(|(_, &q)| q).sum();
        let ask_volume: f64 = self.asks.iter().take(depth).map(|(_, &q)| q).sum();
        let total = bid_volume + ask_volume;

        let obi = if total <= QTY_EPSILON {
            0.0
        } else {
            ((bid_volume - ask_volume) / total).clamp(-1.0, 1.0)
        };

        ObiSnapshot {
            bid_volume,
            ask_volume,
            obi,
            bias: MarketBias::from_obi(obi),
        }
    }

    #[inline]
    fn is_valid_price(price: f64) -> bool {
        price.is_finite() && price > 0.0
    }

    /// Emir defteri derinliği `MAX_BOOK_DEPTH` sınırını aşarsa en uzak kademeleri budar.
    fn prune_depth(&mut self) {
        while self.bids.len() > MAX_BOOK_DEPTH {
            // Bids için en düşük fiyatlı (en uzak) kademeyi sil
            if self.bids.pop_first().is_none() {
                break;
            }
        }

        while self.asks.len() > MAX_BOOK_DEPTH {
            // Asks için en yüksek fiyatlı (en uzak) kademeyi sil
            if self.asks.pop_last().is_none() {
                break;
            }
        }
    }

    /// Faz 21: Anlık emir defteri kademe dağılımı ve spread'den mikro-volatiliteyi ($\sigma_{\text{micro}}$, bps) hesaplar.
    /// Dinamik Stop-Hunt korumalı SL tamponu (`2.5 * sigma_micro_bps`) için kullanılır.
    pub fn realized_micro_volatility_bps(&self) -> f64 {
        let Some(mid) = self.mid_price() else {
            return 8.0;
        };
        if mid <= 0.0 {
            return 8.0;
        }
        let spread_bps = self
            .spread()
            .map(|s| (s / mid) * 10_000.0)
            .unwrap_or(2.0)
            .max(0.5);

        let mut weighted_sq_sum = 0.0;
        let mut total_weight = 0.0;

        for (p, &q) in self.bids.iter().rev().take(5) {
            let dist_bps = ((mid - p.0).abs() / mid) * 10_000.0;
            if dist_bps <= 30.0 {
                weighted_sq_sum += dist_bps * dist_bps * q;
                total_weight += q;
            }
        }
        for (p, &q) in self.asks.iter().take(5) {
            let dist_bps = ((p.0 - mid).abs() / mid) * 10_000.0;
            if dist_bps <= 30.0 {
                weighted_sq_sum += dist_bps * dist_bps * q;
                total_weight += q;
            }
        }

        let book_dispersion_bps = if total_weight > 0.0 {
            (weighted_sq_sum / total_weight).sqrt()
        } else {
            5.0
        };

        (book_dispersion_bps * 0.65 + spread_bps * 1.5).clamp(4.0, 18.0)
    }

    /// Faz 21: Karşı likidite kalesinin hemen önünü (`Kale - 2 tick`) hedeflemek için
    /// fiyata duyarlı tahmini tick adımını döndürür.
    pub fn estimated_tick_size(&self) -> f64 {
        let Some(mid) = self.mid_price() else {
            return 0.01;
        };
        if mid >= 10_000.0 {
            1.0
        } else if mid >= 100.0 {
            0.10
        } else if mid >= 1.0 {
            0.01
        } else if mid >= 0.01 {
            0.0001
        } else {
            0.000001
        }
    }
}

/// 4 borsadan gelen En İyi Alış/Satış (Best Bid/Ask) güncellemelerini ana UI iş parçacığını
/// yormadan izole eden hafifletilmiş Best-Level halkası (Ring Buffer) elemanı (Faz 17).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CrossExchangeTick {
    pub exchange: crate::config::Exchange,
    pub best_bid: f64,
    pub best_ask: f64,
    pub exchange_ts_ms: u64,
    pub local_recv_ms: u64,
    pub calibrated_ts_ms: u64,
}

/// Tek bir borsanın saat kayması kalibre edilmiş anlık BBO (Best Bid/Offer) ve öncülük durumu.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExchangeQuoteState {
    pub exchange: crate::config::Exchange,
    pub best_bid: f64,
    pub best_ask: f64,
    pub mid_price: f64,
    pub spread_usd: f64,
    /// Borsanın resmi WebSocket/REST paket zaman damgası (ms)
    pub exchange_ts_ms: u64,
    /// Faz 36.1: Borsa eşleme motoru (matching engine) orijinal olay zaman damgası (`E` / `ts`)
    pub matching_engine_ms: u64,
    /// Paketin yerel makineye ulaştığı an (ms)
    pub local_recv_ms: u64,
    /// Asimetrik ağ gecikmesi (RTT/2) + saat farkı üstel hareketli ortalaması (ms)
    pub clock_offset_ema_ms: f64,
    /// Ters nedensellikten (Inverted Causality) arındırılmış kalibreli olay zamanı (ms)
    pub calibrated_ts_ms: u64,
    /// Bu borsada son anlamlı fiyat kırılımının gerçekleştiği kalibreli zaman (ms)
    pub last_impulse_calibrated_ms: u64,
    /// Son kırılımın yönü (`1`: Yükseliş, `-1`: Düşüş, `0`: Nötr)
    pub last_impulse_dir: i8,
    /// Bu borsanın fiyat hareketlerine öncülük etme (Leader) sayısı
    pub lead_count: u64,
    /// Toplam alınan BBO güncelleme sayısı
    pub update_count: u64,
}

/// Çapraz borsa arbitraj makası ve kalibreli öncü borsa (Lead-Lag) özeti.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArbitrageSummary {
    /// En yüksek orta fiyata sahip borsa ve fiyatı
    pub high_exchange: crate::config::Exchange,
    pub high_price: f64,
    /// En düşük orta fiyata sahip borsa ve fiyatı
    pub low_exchange: crate::config::Exchange,
    pub low_price: f64,
    /// Borsalar arası mutlak fiyat makası (`high_price - low_price`, USD)
    pub spread_usd: f64,
    /// Baz puan cinsinden makas (`(spread_usd / low_price) * 10_000.0`)
    pub spread_bps: f64,
    /// Doğrudan çapraz arbitraj makası (`En Yüksek Bid - En Düşük Ask`, USD)
    pub direct_arb_usd: f64,
    /// Saat kayması düzeltilmiş verilere göre fiyatı ilk hareket ettiren öncü borsa
    pub leader_exchange: crate::config::Exchange,
    /// Öncü borsanın takipçi borsalara karşı milisaniye cinsinden öncülük farkı
    pub lead_advantage_ms: u64,
    /// Kaç borsadan aktif fiyat verisi alındığı (`1..=4`)
    pub active_exchange_count: usize,
}

/// Saat Kayması Kalibreli Çapraz Borsa Lead-Lag ve Arbitraj Makası Radarı (Faz 17).
#[derive(Debug, Clone)]
pub struct LeadLagRadar {
    /// Borsa bazlı son BBO durumları (`Binance=0, Bybit=1, Okx=2, Coinbase=3`)
    quotes: [Option<ExchangeQuoteState>; 4],
    /// Asenkron yük izolasyonu için sabit kapasiteli Best-Level halka tamponu
    pub ring_buffer: std::collections::VecDeque<CrossExchangeTick>,
    /// Son tespit edilen öncü borsa
    last_leader: Option<(crate::config::Exchange, u64)>,
}

impl Default for LeadLagRadar {
    fn default() -> Self {
        Self::new()
    }
}

impl LeadLagRadar {
    /// Halka tamponu maksimum kapasitesi (UI thread'ini yormadan son 128 çapraz borsa tikini tutar).
    pub const MAX_RING_CAPACITY: usize = 128;

    pub fn new() -> Self {
        Self {
            quotes: [None; 4],
            ring_buffer: std::collections::VecDeque::with_capacity(Self::MAX_RING_CAPACITY),
            last_leader: None,
        }
    }

    /// Parite değiştiğinde tüm çapraz borsa verilerini ve tamponu sıfırlar.
    pub fn reset(&mut self) {
        self.quotes = [None; 4];
        self.ring_buffer.clear();
        self.last_leader = None;
    }

    /// Borsa enum değerini `0..4` dizi indeksine dönüştürür.
    #[inline]
    pub fn exchange_index(exchange: crate::config::Exchange) -> usize {
        match exchange {
            crate::config::Exchange::Binance => 0,
            crate::config::Exchange::Bybit => 1,
            crate::config::Exchange::Okx => 2,
            crate::config::Exchange::Coinbase => 3,
        }
    }

    /// Borsanın başlık biçimindeki adını döndürür (`Binance`, `Bybit`, `OKX`, `Coinbase`).
    pub fn exchange_title(exchange: crate::config::Exchange) -> &'static str {
        match exchange {
            crate::config::Exchange::Binance => "Binance",
            crate::config::Exchange::Bybit => "Bybit",
            crate::config::Exchange::Okx => "OKX",
            crate::config::Exchange::Coinbase => "Coinbase",
        }
    }

    /// Belirli bir borsanın son BBO durumunu döndürür.
    pub fn quote_for(&self, exchange: crate::config::Exchange) -> Option<&ExchangeQuoteState> {
        self.quotes[Self::exchange_index(exchange)].as_ref()
    }

    /// Tüm borsaların sıralı durum listesini döndürür.
    pub fn all_quotes(&self) -> &[Option<ExchangeQuoteState>; 4] {
        &self.quotes
    }

    /// Faz 36.2: İki borsa arasındaki baz fiyat makasını (`target.mid_price - reference.mid_price`, USD) hesaplar.
    pub fn basis_spread_usd(
        &self,
        reference: crate::config::Exchange,
        target: crate::config::Exchange,
    ) -> Option<f64> {
        let ref_quote = self.quote_for(reference)?;
        let target_quote = self.quote_for(target)?;
        Some(target_quote.mid_price - ref_quote.mid_price)
    }

    /// Faz 36.1: NTP drift / saat kayması nötralize edilmiş eşleme motoru zaman farkını (ms) hesaplar.
    pub fn aligned_timestamp_diff_ms(
        &self,
        reference_ex: crate::config::Exchange,
        target_ex: crate::config::Exchange,
        reference_engine_ms: u64,
    ) -> Option<u64> {
        let target_quote = self.quote_for(target_ex)?;
        let ref_offset = self
            .quote_for(reference_ex)
            .map(|q| q.clock_offset_ema_ms)
            .unwrap_or(0.0);
        let ntp_drift = target_quote.clock_offset_ema_ms - ref_offset;
        let aligned_target_ts = (target_quote.matching_engine_ms as f64 + ntp_drift)
            .round()
            .max(0.0) as u64;

        Some(if reference_engine_ms >= aligned_target_ts {
            reference_engine_ms - aligned_target_ts
        } else {
            aligned_target_ts - reference_engine_ms
        })
    }

    /// Bir borsadan gelen yeni En İyi Alış (Best Bid) ve En İyi Satış (Best Ask) verisini işler,
    /// asimetrik ping / saat farkını kalibre eder ve öncü borsayı (Price Leader) günceller.
    pub fn on_quote(
        &mut self,
        exchange: crate::config::Exchange,
        best_bid: f64,
        best_ask: f64,
        exchange_ts_ms: u64,
        local_recv_ms: u64,
    ) {
        if !best_bid.is_finite()
            || !best_ask.is_finite()
            || best_bid <= 0.0
            || best_ask < best_bid
        {
            return;
        }

        let mid_price = (best_bid + best_ask) * 0.5;
        let spread_usd = (best_ask - best_bid).max(0.0);
        let idx = Self::exchange_index(exchange);

        // Ters Nedensellik (Inverted Causality) Koruması:
        // Yerel makineye varış zamanı (`local_recv_ms`) asimetrik ağ gecikmesi içerir
        // (örn. ABD Coinbase 120ms vs AB Binance 35ms).
        // Eğer borsanın resmi `exchange_ts_ms` damgası mevcutsa ve makul aralıktaysa (<= 60s),
        // nedensellik sıralamasında resmi borsa eşleşme motoru zamanı esas alınır.
        let raw_offset_ms = if exchange_ts_ms > 0 {
            (local_recv_ms as f64) - (exchange_ts_ms as f64)
        } else {
            0.0
        };

        let prev_state = self.quotes[idx];
        let clock_offset_ema_ms = match prev_state {
            Some(prev) if prev.update_count > 0 && exchange_ts_ms > 0 => {
                prev.clock_offset_ema_ms * 0.8 + raw_offset_ms * 0.2
            }
            _ => raw_offset_ms,
        };

        let calibrated_ts_ms = if exchange_ts_ms > 0 && raw_offset_ms.abs() <= 60_000.0 {
            exchange_ts_ms
        } else {
            local_recv_ms.saturating_sub(clock_offset_ema_ms.max(0.0) as u64)
        };

        let mut last_impulse_calibrated_ms = prev_state
            .map(|s| s.last_impulse_calibrated_ms)
            .unwrap_or(calibrated_ts_ms);
        let mut last_impulse_dir = prev_state.map(|s| s.last_impulse_dir).unwrap_or(0);
        let lead_count = prev_state.map(|s| s.lead_count).unwrap_or(0);
        let update_count = prev_state
            .map(|s| s.update_count.saturating_add(1))
            .unwrap_or(1);

        // Fiyat kırılımı (impulse) tespiti: orta fiyat anlamlı değiştiyse (>= 0.2 bps veya ilk anlamlı hareket)
        let is_meaningful_move = match prev_state {
            Some(prev) if prev.mid_price > 0.0 => {
                let delta_bps = ((mid_price - prev.mid_price).abs() / prev.mid_price) * 10_000.0;
                delta_bps >= 0.20
            }
            None => true,
            _ => false,
        };

        if is_meaningful_move {
            if let Some(prev) = prev_state {
                let dir = if mid_price > prev.mid_price {
                    1
                } else if mid_price < prev.mid_price {
                    -1
                } else {
                    prev.last_impulse_dir
                };
                last_impulse_dir = dir;
                last_impulse_calibrated_ms = calibrated_ts_ms;
            } else {
                last_impulse_calibrated_ms = calibrated_ts_ms;
            }
        }

        self.quotes[idx] = Some(ExchangeQuoteState {
            exchange,
            best_bid,
            best_ask,
            mid_price,
            spread_usd,
            exchange_ts_ms,
            matching_engine_ms: exchange_ts_ms,
            local_recv_ms,
            clock_offset_ema_ms,
            calibrated_ts_ms,
            last_impulse_calibrated_ms,
            last_impulse_dir,
            lead_count,
            update_count,
        });

        // Eğer anlamlı bir fiyat hareketi olduysa, aynı yönde hareket eden borsalar arasında
        // en erken `last_impulse_calibrated_ms` zamanına sahip olanı Öncü (Leader) ilan et.
        if is_meaningful_move && last_impulse_dir != 0 {
            let mut earliest_ex = exchange;
            let mut earliest_ts = last_impulse_calibrated_ms;
            let mut follower_ts_max = last_impulse_calibrated_ms;
            let mut same_dir_count = 0usize;

            for q in self.quotes.iter().flatten() {
                if q.last_impulse_dir == last_impulse_dir
                    && calibrated_ts_ms.saturating_sub(q.last_impulse_calibrated_ms) <= 5_000
                {
                    same_dir_count += 1;
                    if q.last_impulse_calibrated_ms < earliest_ts {
                        earliest_ts = q.last_impulse_calibrated_ms;
                        earliest_ex = q.exchange;
                    }
                    if q.last_impulse_calibrated_ms > follower_ts_max {
                        follower_ts_max = q.last_impulse_calibrated_ms;
                    }
                }
            }

            if same_dir_count >= 2 {
                let lead_idx = Self::exchange_index(earliest_ex);
                if let Some(leader_state) = &mut self.quotes[lead_idx] {
                    leader_state.lead_count = leader_state.lead_count.saturating_add(1);
                }
                let advantage = follower_ts_max.saturating_sub(earliest_ts);
                self.last_leader = Some((earliest_ex, advantage));
            }
        }

        // Best-Level Ring Buffer'a ekle (Asenkron yük izolasyonu, sıfır bellek şişmesi)
        if self.ring_buffer.len() >= Self::MAX_RING_CAPACITY {
            self.ring_buffer.pop_front();
        }
        self.ring_buffer.push_back(CrossExchangeTick {
            exchange,
            best_bid,
            best_ask,
            exchange_ts_ms,
            local_recv_ms,
            calibrated_ts_ms,
        });
    }

    /// Aktif borsalar arasındaki anlık fiyat makasını ve kalibreli öncü borsayı hesaplar.
    pub fn summary(&self) -> Option<ArbitrageSummary> {
        let active: Vec<&ExchangeQuoteState> = self.quotes.iter().flatten().collect();
        if active.is_empty() {
            return None;
        }

        let mut high = active[0];
        let mut low = active[0];
        let mut max_bid = active[0].best_bid;
        let mut min_ask = active[0].best_ask;

        for &q in &active[1..] {
            if q.mid_price > high.mid_price {
                high = q;
            }
            if q.mid_price < low.mid_price {
                low = q;
            }
            if q.best_bid > max_bid {
                max_bid = q.best_bid;
            }
            if q.best_ask < min_ask {
                min_ask = q.best_ask;
            }
        }

        let spread_usd = (high.mid_price - low.mid_price).max(0.0);
        let spread_bps = if low.mid_price > 0.0 {
            (spread_usd / low.mid_price) * 10_000.0
        } else {
            0.0
        };
        let direct_arb_usd = max_bid - min_ask;

        // Öncü borsayı belirle:
        // 1. Öncülük sayısı (lead_count) en yüksek olan,
        // 2. Eşitlik durumunda en erken kalibreli kırılım zamanına (`last_impulse_calibrated_ms`) sahip olan.
        let (leader_exchange, lead_advantage_ms) = if let Some((last_lead, adv)) = self.last_leader
        {
            let best_by_count = active
                .iter()
                .max_by_key(|q| q.lead_count)
                .map(|q| q.exchange)
                .unwrap_or(last_lead);
            (best_by_count, adv)
        } else {
            let earliest = active
                .iter()
                .min_by_key(|q| q.calibrated_ts_ms)
                .map(|q| q.exchange)
                .unwrap_or(high.exchange);
            let max_ts = active
                .iter()
                .map(|q| q.calibrated_ts_ms)
                .max()
                .unwrap_or(0);
            let min_ts = active
                .iter()
                .map(|q| q.calibrated_ts_ms)
                .min()
                .unwrap_or(0);
            (earliest, max_ts.saturating_sub(min_ts))
        };

        Some(ArbitrageSummary {
            high_exchange: high.exchange,
            high_price: high.mid_price,
            low_exchange: low.exchange,
            low_price: low.mid_price,
            spread_usd,
            spread_bps,
            direct_arb_usd,
            leader_exchange,
            lead_advantage_ms,
            active_exchange_count: active.len(),
        })
    }

    /// Üst bar için minimalist özet rozeti üretir:
    /// Örn: `⚡ Arb Makası: Bybit +$14.20 (Coinbase Öncü - Kalibreli)`
    pub fn formatted_header_badge(&self) -> String {
        match self.summary() {
            Some(sum) if sum.active_exchange_count >= 2 => {
                let spread_str = if sum.spread_usd > 0.0 && sum.spread_usd < 0.01 {
                    format!("+${:.6}", sum.spread_usd)
                } else {
                    format!("+${:.2}", sum.spread_usd)
                };
                format!(
                    "⚡ Arb Makası: {} {} ({} Öncü - Kalibreli)",
                    Self::exchange_title(sum.high_exchange),
                    spread_str,
                    Self::exchange_title(sum.leader_exchange),
                )
            }
            Some(sum) => {
                format!(
                    "⚡ Arb Makası: {} Aktif ([x] Kalibre)",
                    Self::exchange_title(sum.high_exchange)
                )
            }
            None => "⚡ Arb Makası: Kalibre Ediliyor...".to_string(),
        }
    }

    /// Faz 21: Öncü borsanın (`👑 Leader`) kırılım yönünün veya çapraz borsa prim/iskonto makasının
    /// hedeflenen işlem yönünü (`is_long == true` -> LONG, `false` -> SHORT) onaylayıp onaylamadığını döndürür.
    pub fn confirms_direction(
        &self,
        active_exchange: crate::config::Exchange,
        is_long: bool,
    ) -> bool {
        let Some(sum) = self.summary() else {
            return false;
        };
        if let Some(leader_q) = self.quote_for(sum.leader_exchange) {
            if is_long && leader_q.last_impulse_dir > 0 {
                return true;
            }
            if !is_long && leader_q.last_impulse_dir < 0 {
                return true;
            }
        }
        if sum.active_exchange_count >= 2 && sum.spread_bps >= 0.4 {
            if is_long && sum.high_exchange != active_exchange {
                return true;
            }
            if !is_long && sum.low_exchange != active_exchange {
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ordered_price_ord_eq_consistency() {
        let p_neg_zero = OrderedPrice::new(-0.0);
        let p_pos_zero = OrderedPrice::new(0.0);
        assert_eq!(p_neg_zero, p_pos_zero);
        assert_eq!(p_neg_zero.cmp(&p_pos_zero), Ordering::Equal);
    }

    #[test]
    fn test_snapshot_and_top_levels_with_whale_walls() {
        let mut book = OrderBook::new();
        book.apply_snapshot(
            100,
            &[(68_435.0, 18.90), (68_439.5, 6.20), (68_430.0, 3.50)],
            &[(68_445.0, 145.80), (68_440.0, 4.10), (68_450.0, 12.40)],
        );

        assert!(book.is_synced);
        assert_eq!(book.best_bid(), Some((68_439.5, 6.20)));
        assert_eq!(book.best_ask(), Some((68_440.0, 4.10)));

        let spread = book.spread().expect("Spread hesaplanmalı");
        assert!((spread - 0.50).abs() < 1e-6);

        // $500k eşiği ile Top 3 Ask kontrolü: 145.80 BTC @ 68,445 (~$9.98M) balina duvarı olmalı
        let top_asks = book.top_asks(3, 500_000.0);
        assert_eq!(top_asks.len(), 3);
        assert_eq!(top_asks[0].price, 68_440.0);
        assert!(!top_asks[0].is_whale_wall);
        assert_eq!(top_asks[1].price, 68_445.0);
        assert!(top_asks[1].is_whale_wall);

        // Top 3 Bid sıralaması (en yüksekten en düşüğe)
        let top_bids = book.top_bids(3, 500_000.0);
        assert_eq!(top_bids[0].price, 68_439.5);
        assert_eq!(top_bids[1].price, 68_435.0);
        assert!(top_bids[1].is_whale_wall); // 18.90 * 68435 = ~$1.29M >= $500k
        assert_eq!(top_bids[2].price, 68_430.0);
    }

    #[test]
    fn test_apply_delta_updates_and_removes_zero_qty_levels() {
        let mut book = OrderBook::new();
        book.apply_snapshot(
            100,
            &[(68_439.5, 6.20), (68_435.0, 18.90)],
            &[(68_440.0, 4.10), (68_445.0, 145.80)],
        );

        // İlk delta: 68,445.00 kademesindeki 145.80 BTC duvarı 0.0 ile siliniyor (Spoof çekilmesi!)
        // ve 68,439.50 Bid kademesi 10.0 BTC'ye güncelleniyor.
        let changes = book
            .apply_delta(
                100,
                102,
                &[(68_439.5, 10.0)],
                &[(68_445.0, 0.0)],
            )
            .expect("Geçerli delta uygulanmalı");

        assert_eq!(book.last_update_id, 102);
        assert_eq!(book.visible_quantity(BookSide::Bid, 68_439.5), 10.0);
        assert_eq!(book.visible_quantity(BookSide::Ask, 68_445.0), 0.0);
        assert_eq!(changes.len(), 2);
        assert_eq!(
            changes[1],
            LevelChange {
                side: BookSide::Ask,
                price: 68_445.0,
                previous_qty: 145.80,
                new_qty: 0.0,
            }
        );
    }

    #[test]
    fn test_apply_delta_detects_sequence_gap() {
        let mut book = OrderBook::new();
        book.apply_snapshot(100, &[(68_400.0, 5.0)], &[(68_401.0, 5.0)]);

        // 100 + 1 = 101 beklenirken 105 gelirse sequence gap hatası dönmeli ve is_synced = false olmalı
        let res = book.apply_delta(105, 108, &[(68_400.0, 6.0)], &[]);
        assert!(res.is_err());
        assert!(!book.is_synced);
    }

    #[test]
    fn test_obi_calculation_bullish_bearish_neutral() {
        let mut book = OrderBook::new();
        // README örneği: Bids = 6.20 + 18.90 + 3.50 = 28.60 BTC
        // Asks = 4.10 + 145.80 + 12.40 = 162.30 BTC
        // OBI = (28.60 - 162.30) / (28.60 + 162.30) = -133.70 / 190.90 ≈ -0.7003 (DÜŞÜŞ / Bearish)
        book.apply_snapshot(
            50,
            &[(68_439.5, 6.20), (68_435.0, 18.90), (68_430.0, 3.50)],
            &[(68_440.0, 4.10), (68_445.0, 145.80), (68_450.0, 12.40)],
        );

        let snap = book.obi_snapshot(3);
        assert!((snap.bid_volume - 28.60).abs() < 1e-6);
        assert!((snap.ask_volume - 162.30).abs() < 1e-6);
        assert!(snap.obi < -0.60);
        assert_eq!(snap.bias, MarketBias::Bearish);
        assert_eq!(snap.bias.label_tr(), "DÜŞÜŞ");

        // Alış baskısı yüksek senaryo (Bullish)
        book.apply_snapshot(51, &[(68_400.0, 80.0)], &[(68_401.0, 20.0)]);
        let bull_snap = book.obi_snapshot(5);
        assert!((bull_snap.obi - 0.60).abs() < 1e-6);
        assert_eq!(bull_snap.bias, MarketBias::Bullish);
        assert_eq!(bull_snap.bias.label_tr(), "YÜKSELİŞ");
    }

    #[test]
    fn test_dynamic_whale_threshold_and_estimate_qty() {
        let mut book = OrderBook::new();
        // BTC paritesi simülasyonu (~$68,000 orta fiyat)
        book.apply_snapshot(
            1,
            &[(68_000.0, 2.0), (67_900.0, 3.0)],
            &[(68_100.0, 2.5), (68_200.0, 1.5)],
        );

        let mid = book.mid_price().expect("Mid price hesaplanabilmeli");
        assert_eq!(mid, 68_050.0);

        // Taban hedef: $100,000
        let eff_threshold = book.calculate_dynamic_whale_threshold(5, 100_000.0);
        assert!(eff_threshold >= 100_000.0);

        let est_qty = book.estimate_whale_qty(eff_threshold).expect("Tahmini adet hesaplanmalı");
        assert!(est_qty > 1.0 && est_qty < 10.0); // ~1.47 BTC
    }

    #[test]
    fn test_cvd_tracker_calculation_rolling_ratio_and_reset() {
        let mut cvd = CvdTracker::new();
        // 1. İşlem: 100,000 USD Taker Buy (is_buyer_maker = false) @ t=1000
        cvd.on_trade(100_000.0, false, 1_000);
        assert_eq!(cvd.cumulative_usd, 100_000.0);

        // 2. İşlem: 40,000 USD Taker Sell (is_buyer_maker = true) @ t=2000
        cvd.on_trade(40_000.0, true, 2_000);
        assert_eq!(cvd.cumulative_usd, 60_000.0);

        // 60s oranı: Alıcı = 100k / 140k ≈ %71.4, Satıcı ≈ %28.6
        let (buy_pct, sell_pct) = cvd.rolling_60s_ratio(2_500);
        assert!(buy_pct > 70.0 && buy_pct < 72.0);
        assert!(sell_pct > 28.0 && sell_pct < 30.0);

        let summary = cvd.formatted_summary(2_500);
        assert!(summary.contains("+$60k"));
        assert!(summary.contains("71% Alıcı"));

        // Reset testi
        cvd.reset();
        assert_eq!(cvd.cumulative_usd, 0.0);
        assert_eq!(cvd.total_buy_usd, 0.0);
    }

    #[test]
    fn test_find_liquidity_fortresses_support_and_resistance() {
        let mut book = OrderBook::new();
        // Bids: 68,000'de 2.0 BTC ($136k), 67,500'de 15.0 BTC ($1.01M -> En büyük Destek!)
        // Asks: 68,100'de 1.5 BTC ($102k), 68,500'de 20.0 BTC ($1.37M -> En büyük Direnç!)
        book.apply_snapshot(
            10,
            &[(68_000.0, 2.0), (67_500.0, 15.0)],
            &[(68_100.0, 1.5), (68_500.0, 20.0)],
        );

        let clusters = book.find_liquidity_fortresses(20);
        let support = clusters.support.expect("Destek kalesi bulunmalı");
        assert_eq!(support.price, 67_500.0);
        assert_eq!(support.quantity, 15.0);
        assert!(support.notional_usd > 1_000_000.0);
        assert!(support.distance_pct < 0.0); // fiyattan daha düşük

        let resistance = clusters.resistance.expect("Direnç kalesi bulunmalı");
        assert_eq!(resistance.price, 68_500.0);
        assert_eq!(resistance.quantity, 20.0);
        assert!(resistance.notional_usd > 1_300_000.0);
        assert!(resistance.distance_pct > 0.0); // fiyattan daha yüksek
    }

    #[test]
    fn test_calibrated_lead_lag_inverted_causality_defense_and_spread() {
        use crate::config::Exchange;
        let mut radar = LeadLagRadar::new();

        // Başlangıç durumu: tüm borsalar $68,000.00 orta fiyatta dengede
        radar.on_quote(Exchange::Binance, 67_999.5, 68_000.5, 1_000, 1_035);
        radar.on_quote(Exchange::Bybit, 67_999.5, 68_000.5, 1_000, 1_045);
        radar.on_quote(Exchange::Coinbase, 67_999.5, 68_000.5, 1_000, 1_120);

        // Ters Nedensellik (Inverted Causality) Senaryosu:
        // Kırılım gerçekte önce Coinbase'de (exchange_ts = 2_000) başlıyor, ancak ABD mesafesi nedeniyle
        // yerel bilgisayara 120ms gecikmeyle (local_recv = 2_120) ulaşıyor.
        // Bybit ise kırılımı 40ms sonra (exchange_ts = 2_040) yapıyor ama 45ms ping ile
        // yerel bilgisayara daha erken (local_recv = 2_085) ulaşıyor!
        radar.on_quote(Exchange::Bybit, 68_023.70, 68_024.70, 2_040, 2_085); // Mid = 68,024.20
        radar.on_quote(Exchange::Coinbase, 68_009.50, 68_010.50, 2_000, 2_120); // Mid = 68,010.00

        let summary = radar.summary().expect("Arbitraj özeti üretilmeli");
        assert_eq!(summary.high_exchange, Exchange::Bybit);
        assert_eq!(summary.low_exchange, Exchange::Binance);
        // Makas: Bybit ($68,024.20) - Coinbase ($68,010.00) veya Binance ($68,000.00)
        assert!((summary.high_price - 68_024.20).abs() < 1e-4);
        // Kalibreli zaman damgası sayesinde yerel varışı geç olsa bile gerçek öncü Coinbase olmalı!
        assert_eq!(summary.leader_exchange, Exchange::Coinbase);
        assert_eq!(summary.lead_advantage_ms, 40);

        // İki borsalı makas kontrolü (Coinbase $68,010.00 vs Bybit $68,024.20 -> +$14.20)
        let mut radar_two = LeadLagRadar::new();
        radar_two.on_quote(Exchange::Coinbase, 67_999.5, 68_000.5, 1_000, 1_120);
        radar_two.on_quote(Exchange::Bybit, 67_999.5, 68_000.5, 1_000, 1_040);
        radar_two.on_quote(Exchange::Coinbase, 68_009.5, 68_010.5, 2_000, 2_120); // Mid: 68,010.00
        radar_two.on_quote(Exchange::Bybit, 68_023.7, 68_024.7, 2_040, 2_080); // Mid: 68,024.20

        let badge = radar_two.formatted_header_badge();
        assert_eq!(
            badge,
            "⚡ Arb Makası: Bybit +$14.20 (Coinbase Öncü - Kalibreli)"
        );

        // Ring buffer sınır kontrolü (MAX_RING_CAPACITY = 128)
        for i in 0..200 {
            radar_two.on_quote(
                Exchange::Binance,
                68_000.0 + i as f64,
                68_001.0 + i as f64,
                3_000 + i,
                3_035 + i,
            );
        }
        assert_eq!(radar_two.ring_buffer.len(), LeadLagRadar::MAX_RING_CAPACITY);
    }

    #[test]
    fn test_session_vwap_warmup_gate_and_sigma_bands() {
        let mut tracker = SessionVwapTracker::new();

        // İlk 2 saniyelik veride (3 işlem) VWAP henüz ısınmamış (is_warmed_up == false) olmalı!
        tracker.on_trade(68_000.0, 2.0, 1_000);
        tracker.on_trade(68_050.0, 2.0, 2_000);
        tracker.on_trade(67_950.0, 2.0, 3_000);
        let early_snap = tracker.snapshot(3_000).expect("VWAP özeti üretilmeli");
        assert!(!early_snap.is_warmed_up);

        // 8+ işlem ve >= 15s süre tamamlandığında (t = 18_000ms) ısınma kilidi açılmalı (is_warmed_up == true)
        for i in 0..6 {
            let price = if i % 2 == 0 { 68_020.0 } else { 67_980.0 };
            tracker.on_trade(price, 3.0, 5_000 + (i as u64) * 2_600);
        }
        let warm_snap = tracker.snapshot(18_500).expect("Isınmış VWAP özeti");
        assert!(warm_snap.is_warmed_up);
        assert!((warm_snap.vwap - 68_000.0).abs() < 1.0);
        assert!(warm_snap.upper_2sigma > warm_snap.upper_1sigma);
        assert!(warm_snap.lower_2sigma < warm_snap.lower_1sigma);
        assert_eq!(warm_snap.session_high, Some(68_050.0));
        assert_eq!(warm_snap.session_low, Some(67_950.0));
    }
}
