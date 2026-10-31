use crate::config::AppConfig;
use crate::detector::AnomalyDetector;
use crate::orderbook::OrderBook;

/// Terminal kullanıcı arayüzü (TUI) uygulama durumu.
pub struct AppState {
    pub config: AppConfig,
    pub orderbook: OrderBook,
    pub detector: AnomalyDetector,
    pub should_quit: bool,
}

impl AppState {
    pub fn new(config: AppConfig) -> Self {
        Self {
            config,
            orderbook: OrderBook::new(),
            detector: AnomalyDetector::new(200),
            should_quit: false,
        }
    }
}

