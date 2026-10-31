use std::collections::VecDeque;

/// Emir yönü (Alış veya Satış kademesi).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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

/// Tespit edilen piyasa anomalisi türü.
#[derive(Debug, Clone)]
pub enum AnomalyKind {
    /// 👻 Balina Spoofing (Sahte Duvar Çekilmesi)
    Spoof {
        side: Side,
        pulled_qty: f64,
        notional_usd: f64,
        duration_ms: u64,
        fill_rate_pct: f64,
    },
    /// 🧊 Buzdağı (Iceberg) Gizli Emir
    Iceberg {
        side: Side,
        visible_qty: f64,
        executed_qty: f64,
    },
    /// ⚖️ Ani Emir Defteri Dengesizliği (OBI) Kayması
    ObiShift {
        previous_obi: f64,
        current_obi: f64,
    },
}

/// IDS Radarı üzerinde gösterilecek tek bir anomali kaydı.
#[derive(Debug, Clone)]
pub struct AnomalyRecord {
    pub timestamp: String,
    pub kind: AnomalyKind,
}

/// Manipülasyon ve Anomali Tespit Motoru (IDS).
#[derive(Debug, Default)]
pub struct AnomalyDetector {
    pub logs: VecDeque<AnomalyRecord>,
    pub max_logs: usize,
}

impl AnomalyDetector {
    pub fn new(max_logs: usize) -> Self {
        Self {
            logs: VecDeque::with_capacity(max_logs),
            max_logs,
        }
    }

    pub fn clear_logs(&mut self) {
        self.logs.clear();
    }
}

