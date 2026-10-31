use std::collections::BTreeMap;
use std::cmp::Ordering;

/// `f64` fiyat anahtarlarını `BTreeMap` içinde sıralı tutmak için sarmalayıcı tip.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OrderedPrice(pub f64);

impl Eq for OrderedPrice {}

impl PartialOrd for OrderedPrice {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for OrderedPrice {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.total_cmp(&other.0)
    }
}

/// Tek bir fiyat kademesindeki görünür derinlik bilgisi.
#[derive(Debug, Clone)]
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
    pub fn label_tr(&self) -> &'static str {
        match self {
            MarketBias::Bullish => "YÜKSELİŞ",
            MarketBias::Bearish => "DÜŞÜŞ",
            MarketBias::Neutral => "NÖTR",
        }
    }
}

/// Yerel Seviye 2 (L2) Emir Defteri durumu.
#[derive(Debug, Default, Clone)]
pub struct OrderBook {
    pub last_update_id: u64,
    pub bids: BTreeMap<OrderedPrice, f64>,
    pub asks: BTreeMap<OrderedPrice, f64>,
}

impl OrderBook {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn clear(&mut self) {
        self.last_update_id = 0;
        self.bids.clear();
        self.asks.clear();
    }
}

