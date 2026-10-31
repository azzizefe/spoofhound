use serde::Deserialize;

/// Borsadan gelen canlı piyasa olaylarını temsil eder.
#[derive(Debug, Clone)]
pub enum MarketEvent {
    /// Başlangıç REST L2 Emir Defteri Snapshot verisi
    DepthSnapshot {
        last_update_id: u64,
        bids: Vec<(f64, f64)>,
        asks: Vec<(f64, f64)>,
    },
    /// 100ms WebSocket L2 Delta güncellemesi
    DepthDelta {
        first_update_id: u64,
        final_update_id: u64,
        bids: Vec<(f64, f64)>,
        asks: Vec<(f64, f64)>,
    },
    /// Gerçekleşen anlık işlem (Iceberg ve Spoof doluluk oranı tespiti için)
    Trade {
        price: f64,
        quantity: f64,
        is_buyer_maker: bool,
        timestamp_ms: u64,
    },
    /// Bağlantı durumu bilgisi
    Status(String),
}

/// Binance REST Depth Snapshot yanıt modeli
#[derive(Debug, Deserialize)]
pub struct RestDepthSnapshot {
    #[serde(rename = "lastUpdateId")]
    pub last_update_id: u64,
    pub bids: Vec<[String; 2]>,
    pub asks: Vec<[String; 2]>,
}

