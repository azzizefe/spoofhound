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
}
