/// Çalışma zamanı yapılandırması ve varsayılan eşik değerleri.
#[derive(Debug, Clone)]
pub struct AppConfig {
    /// Aktif izlenen işlem çifti (örn. "BTCUSDT")
    pub symbol: String,
    /// Desteklenen hızlı geçiş pariteleri (`[s]` kısayolu için)
    pub available_symbols: Vec<String>,
    /// Aktif sembol indeksi
    pub symbol_index: usize,
    /// WebSocket delta akış hızı etiketi
    pub stream_interval: String,
    /// Balina / Spoof tespiti için minimum dolar eşiği (`[f]` kısayolu için)
    pub threshold_usd: f64,
    /// Ön tanımlı dolar eşik seçenekleri
    pub available_thresholds: Vec<f64>,
    /// Aktif eşik indeksi
    pub threshold_index: usize,
    /// OBI hesaplamasında dikkate alınacak kademe derinliği
    pub obi_depth: usize,
}

impl Default for AppConfig {
    fn default() -> Self {
        let available_symbols = vec![
            "BTCUSDT".to_string(),
            "ETHUSDT".to_string(),
            "SOLUSDT".to_string(),
            "BNBUSDT".to_string(),
        ];
        let available_thresholds = vec![100_000.0, 250_000.0, 500_000.0, 1_000_000.0, 5_000_000.0];

        Self {
            symbol: available_symbols[0].clone(),
            available_symbols,
            symbol_index: 0,
            stream_interval: "100ms".to_string(),
            threshold_usd: available_thresholds[2], // Varsayılan: $500k
            available_thresholds,
            threshold_index: 2,
            obi_depth: 10,
        }
    }
}

impl AppConfig {
    /// `[s]` tuşuna basıldığında sıradaki işlem çiftine geçer.
    pub fn next_symbol(&mut self) -> &str {
        self.symbol_index = (self.symbol_index + 1) % self.available_symbols.len();
        self.symbol = self.available_symbols[self.symbol_index].clone();
        &self.symbol
    }

    /// `[f]` tuşuna basıldığında sıradaki balina filtre eşiğine geçer.
    pub fn next_threshold(&mut self) -> f64 {
        self.threshold_index = (self.threshold_index + 1) % self.available_thresholds.len();
        self.threshold_usd = self.available_thresholds[self.threshold_index];
        self.threshold_usd
    }

    /// Aktif filtre eşiğini okunabilir metin olarak döndürür (örn. "$500k", "$1M").
    pub fn formatted_threshold(&self) -> String {
        if self.threshold_usd >= 1_000_000.0 {
            format!("${:.0}M", self.threshold_usd / 1_000_000.0)
        } else {
            format!("${:.0}k", self.threshold_usd / 1_000.0)
        }
    }
}

