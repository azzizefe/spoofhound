/// Varsayılan hızlı geçiş ve arama havuzundaki popüler yüksek hacimli işlem çiftleri (110+ Parite).
pub const DEFAULT_POPULAR_SYMBOLS: &[&str] = &[
    // --- Mega-Cap & Blue Chip L1 ---
    "BTCUSDT",
    "ETHUSDT",
    "SOLUSDT",
    "BNBUSDT",
    "XRPUSDT",
    "DOGEUSDT",
    "ADAUSDT",
    "AVAXUSDT",
    "TONUSDT",
    "DOTUSDT",
    "NEARUSDT",
    "TRXUSDT",
    "LTCUSDT",
    "BCHUSDT",
    "ATOMUSDT",
    "ICPUSDT",
    "HBARUSDT",
    "KASUSDT",
    // --- Yeni Nesil L1 / L2 & Modüler Altyapı ---
    "SUIUSDT",
    "APTUSDT",
    "ARBUSDT",
    "OPUSDT",
    "TIAUSDT",
    "SEIUSDT",
    "STRKUSDT",
    "ZKUSDT",
    "BLASTUSDT",
    "MANTAUSDT",
    "STXUSDT",
    "RUNEUSDT",
    "EIGENUSDT",
    "ZROUSDT",
    "DYMUSDT",
    "ALTUSDT",
    "SAGAUSDT",
    "OMNIUSDT",
    "TAIKOUSDT",
    "SCRUSDT",
    "AXLUSDT",
    "SAFEUSDT",
    "KAIAUSDT",
    // --- Yapay Zeka (AI & DePIN & Compute) ---
    "TAOUSDT",
    "FETUSDT",
    "RENDERUSDT",
    "WLDUSDT",
    "IOUSDT",
    "ARKMUSDT",
    "GRASSUSDT",
    "AIOZUSDT",
    "ATHUSDT",
    "SPECUSDT",
    "NOSUSDT",
    "GLMUSDT",
    // --- Yeni & Çılgın Hacimli Memecoinler (Balina Manipülasyon Cenneti) ---
    "PEPEUSDT",
    "WIFUSDT",
    "BONKUSDT",
    "SHIBUSDT",
    "FLOKIUSDT",
    "POPCATUSDT",
    "NEIROUSDT",
    "BOMEUSDT",
    "MEWUSDT",
    "TURBOUSDT",
    "BRETTUSDT",
    "GOATUSDT",
    "MOODENGUSDT",
    "SPXUSDT",
    "DEGENUSDT",
    "GIGAUSDT",
    "PONKEUSDT",
    "SLERFUSDT",
    "MYROUSDT",
    "1000SATSUSDT",
    "ORDIUSDT",
    // --- DeFi, Restaking, DEX & Kurumsal RWA ---
    "LINKUSDT",
    "UNIUSDT",
    "AAVEUSDT",
    "INJUSDT",
    "ENAUSDT",
    "ETHFIUSDT",
    "PENDLEUSDT",
    "ONDOUSDT",
    "JUPUSDT",
    "PYTHUSDT",
    "RAYUSDT",
    "WUSDT",
    "JTOUSDT",
    "CRVUSDT",
    "MKRUSDT",
    "SNXUSDT",
    "DYDXUSDT",
    "LDOUSDT",
    "COMPUSDT",
    "1INCHUSDT",
    // --- Tarihi Balina Squeeze & Ani Pump/Dump Tokenları ---
    "TRBUSDT",
    "BLZUSDT",
    "GASUSDT",
    "LOOMUSDT",
    "BIGTIMEUSDT",
    // --- Web3 Gaming & Metaverse / NFT ---
    "IMXUSDT",
    "BLURUSDT",
    "PORTALUSDT",
    "BEAMUSDT",
    "PIXELUSDT",
    "XAIUSDT",
    "GALAUSDT",
    // --- Telegram / Mini-App Ekosistemi ---
    "NOTUSDT",
    "DOGSUSDT",
    "CATIUSDT",
    "HMSTRUSDT",
    // --- Merkeziyetsiz Depolama & Diğer ---
    "ARUSDT",
    "FILUSDT",
];

/// Bilinen karşıt varlık (quote asset) sonekleri.
const KNOWN_QUOTE_SUFFIXES: &[&str] = &["USDT", "USDC", "FDUSD", "BUSD"];

/// Desteklenen canlı kripto para borsaları (Sıfır API Anahtarı).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Exchange {
    Binance,
    Bybit,
    Okx,
    Coinbase,
}

impl Exchange {
    /// Desteklenen tüm borsaların sıralı listesi.
    pub const ALL: &'static [Exchange] = &[
        Exchange::Binance,
        Exchange::Bybit,
        Exchange::Okx,
        Exchange::Coinbase,
    ];

    /// Borsa adını büyük harfli etiket olarak döndürür.
    pub fn as_str(&self) -> &'static str {
        match self {
            Exchange::Binance => "BINANCE",
            Exchange::Bybit => "BYBIT",
            Exchange::Okx => "OKX",
            Exchange::Coinbase => "COINBASE",
        }
    }

    /// `[e]` tuşuna basıldığında sıradaki borsaya geçer.
    pub fn next(self) -> Self {
        match self {
            Exchange::Binance => Exchange::Bybit,
            Exchange::Bybit => Exchange::Okx,
            Exchange::Okx => Exchange::Coinbase,
            Exchange::Coinbase => Exchange::Binance,
        }
    }

    /// Kanonik sembol adını (örn. `"BTCUSDT"`) ilgili borsanın yerel sembol formatına dönüştürür:
    /// - **Binance / Bybit:** `"BTCUSDT"`
    /// - **OKX:** `"BTC-USDT"`
    /// - **Coinbase:** `"BTC-USD"`
    pub fn format_symbol(&self, canonical_symbol: &str) -> String {
        let upper = canonical_symbol.trim().to_ascii_uppercase();
        let (base, quote) = split_base_quote(&upper);
        match self {
            Exchange::Binance | Exchange::Bybit => format!("{base}{quote}"),
            Exchange::Okx => format!("{base}-{quote}"),
            Exchange::Coinbase => {
                let cb_quote = if quote == "USDT" || quote == "FDUSD" || quote == "BUSD" {
                    "USD"
                } else {
                    quote
                };
                format!("{base}-{cb_quote}")
            }
        }
    }
}

/// Birleşik sembolü (`"BTCUSDT"`) baz (`"BTC"`) ve karşıt (`"USDT"`) varlık olarak ikiye ayırır.
pub fn split_base_quote(symbol: &str) -> (&str, &str) {
    for suffix in KNOWN_QUOTE_SUFFIXES {
        if let Some(base) = symbol.strip_suffix(suffix) {
            if !base.is_empty() {
                return (base, suffix);
            }
        }
    }
    if let Some((base, quote)) = symbol.split_once('-') {
        if !base.is_empty() && !quote.is_empty() {
            return (base, quote);
        }
    }
    (symbol, "USDT")
}

/// Balina duvarı filtreleme modu (Otomatik Dinamik Kuant Kalibrasyonu vs Manuel).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThresholdMode {
    /// Emir defteri likidite derinliğine ve coin fiyatına göre dinamik USD kalibrasyonu.
    Auto,
    /// Kullanıcının `[f]` tuşuyla belirlediği sabit dolar ($) eşiği.
    Manual,
}

impl ThresholdMode {
    /// TUI üzerinde gösterilecek Türkçe mod etiketi.
    pub fn label_tr(&self) -> &'static str {
        match self {
            ThresholdMode::Auto => "OTO",
            ThresholdMode::Manual => "MAN",
        }
    }

    /// Modu tersine çevirir (`[a]` tuşu için).
    pub fn toggle(self) -> Self {
        match self {
            ThresholdMode::Auto => ThresholdMode::Manual,
            ThresholdMode::Manual => ThresholdMode::Auto,
        }
    }
}

/// Ağ katmanının (`network.rs`) dinleyeceği aktif borsa ve sembol hedefi.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamTarget {
    pub exchange: Exchange,
    pub symbol: String,
}

/// Çalışma zamanı yapılandırması ve varsayılan eşik değerleri.
#[derive(Debug, Clone)]
pub struct AppConfig {
    /// Aktif borsa (`Binance`, `Bybit`, `Okx`, `Coinbase`)
    pub exchange: Exchange,
    /// Aktif izlenen işlem çifti (örn. "BTCUSDT")
    pub symbol: String,
    /// Desteklenen hızlı geçiş pariteleri (`[s]`, `[p]` ve `[/]` arama için)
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
    /// Balina eşiği çalışma modu (`Auto` veya `Manual`)
    pub threshold_mode: ThresholdMode,
    /// OBI hesaplamasında dikkate alınacak kademe derinliği
    pub obi_depth: usize,
    /// Faz 19: Taktik sesli zil ve görsel flaş alarmı aktif mi? (`[b]` kısayolu)
    pub alarm_enabled: bool,
    /// Faz 19: Aynı yöndeki anomaliler için temel soğuma süresi (milisaniye, varsayılan 15000ms = 15s)
    pub alarm_base_cooldown_ms: u64,
    /// Faz 22: Başlangıç sermayesi seçenekleri (`$100`, `$300`, `$1,000`)
    pub vault_presets_usd: Vec<f64>,
    /// Faz 22: Aktif başlangıç sermayesi indeksi
    pub vault_preset_index: usize,
    /// Faz 22: Aktif başlangıç kasa sermayesi (`$100.0` varsayılan)
    pub initial_vault_usd: f64,
    /// Faz 22: 2x bileşik büyüme hedef süresi (`60` gün)
    pub target_days_2x: u32,
    /// Faz 22: Sert efektif kaldıraç tavanı (`3.0` -> `Max 3x`)
    pub max_effective_leverage: f64,
    /// Faz 22: Maksimum komisyon/kayma erozyonu eşiği (`20.0` -> `%20` üzeriyse Maker Post-Only zorunlu)
    pub max_fee_erosion_pct: f64,
    /// Faz 22: Günlük zarar kesici şalter sınırı (`3.0` -> `-%3.0`)
    pub daily_loss_circuit_breaker_pct: f64,
    /// Faz 22: Günlük `2x` bileşik büyüme hedef yüzdesi (`1.16` -> `+1.16%/gün`)
    pub daily_compound_target_pct: f64,
}

impl Default for AppConfig {
    fn default() -> Self {
        let available_symbols: Vec<String> = DEFAULT_POPULAR_SYMBOLS
            .iter()
            .map(|&s| s.to_string())
            .collect();
        let available_thresholds = vec![100_000.0, 250_000.0, 500_000.0, 1_000_000.0, 5_000_000.0];
        let vault_presets_usd = vec![100.0, 300.0, 1_000.0];

        Self {
            exchange: Exchange::Binance,
            symbol: available_symbols[0].clone(),
            available_symbols,
            symbol_index: 0,
            stream_interval: "100ms".to_string(),
            threshold_usd: available_thresholds[2], // Varsayılan: $500k
            available_thresholds,
            threshold_index: 2,
            threshold_mode: ThresholdMode::Auto, // Faz 11: Varsayılan olarak Akıllı Kuant Modu Açık
            obi_depth: 10,
            alarm_enabled: true,
            alarm_base_cooldown_ms: 15_000,
            vault_presets_usd,
            vault_preset_index: 0,
            initial_vault_usd: 100.0,
            target_days_2x: 60,
            max_effective_leverage: 3.0,
            max_fee_erosion_pct: 20.0,
            daily_loss_circuit_breaker_pct: 3.0,
            daily_compound_target_pct: 1.16,
        }
    }
}

impl AppConfig {
    /// Aktif borsa ve sembol bilgisini `StreamTarget` olarak döndürür.
    pub fn stream_target(&self) -> StreamTarget {
        StreamTarget {
            exchange: self.exchange,
            symbol: self.symbol.clone(),
        }
    }

    /// `[e]` tuşuna basıldığında sıradaki borsaya (`BINANCE -> BYBIT -> OKX -> COINBASE`) geçer.
    pub fn next_exchange(&mut self) -> Exchange {
        self.exchange = self.exchange.next();
        self.exchange
    }

    /// `[s]` tuşuna basıldığında sıradaki işlem çiftine geçer.
    pub fn next_symbol(&mut self) -> &str {
        if self.available_symbols.is_empty() {
            return &self.symbol;
        }
        self.symbol_index = (self.symbol_index + 1) % self.available_symbols.len();
        self.symbol = self.available_symbols[self.symbol_index].clone();
        &self.symbol
    }

    /// `[p]` tuşuna basıldığında bir önceki işlem çiftine geçer.
    pub fn prev_symbol(&mut self) -> &str {
        if self.available_symbols.is_empty() {
            return &self.symbol;
        }
        if self.symbol_index == 0 {
            self.symbol_index = self.available_symbols.len() - 1;
        } else {
            self.symbol_index -= 1;
        }
        self.symbol = self.available_symbols[self.symbol_index].clone();
        &self.symbol
    }

    /// Kullanıcının girdiği ham sembol metnini (örn. `"pepe"`, `"solusdt"`, `"ena"`)
    /// standart borsa parite formatına (`"PEPEUSDT"`, `"SOLUSDT"`, `"ENAUSDT"`) dönüştürür.
    pub fn normalize_symbol_input(raw: &str) -> Option<String> {
        let cleaned: String = raw
            .trim()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .map(|c| c.to_ascii_uppercase())
            .collect();

        if cleaned.len() < 2 {
            return None;
        }

        let has_known_suffix = KNOWN_QUOTE_SUFFIXES
            .iter()
            .any(|suffix| cleaned.ends_with(suffix) && cleaned.len() > suffix.len());

        if has_known_suffix {
            Some(cleaned)
        } else {
            Some(format!("{cleaned}USDT"))
        }
    }

    /// Verilen sorgu metnine göre eşleşen sembol adaylarını döndürür.
    /// Eğer kullanıcı listede olmayan yeni bir coin adı yazdıysa (örn. `"ENA"`),
    /// otomatik olarak `"ENAUSDT"` seçeneğini de aday listesine ekler.
    pub fn filter_symbols(&self, query: &str) -> Vec<String> {
        let q: String = query
            .trim()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .map(|c| c.to_ascii_uppercase())
            .collect();

        if q.is_empty() {
            return self.available_symbols.clone();
        }

        let mut matches: Vec<String> = self
            .available_symbols
            .iter()
            .filter(|sym| sym.contains(&q))
            .cloned()
            .collect();

        // Tam başlangıç eşleşmelerini (starts_with) üst sıraya taşı
        matches.sort_by_key(|sym| (!sym.starts_with(&q), sym.clone()));

        if let Some(normalized) = Self::normalize_symbol_input(&q) {
            if !matches.iter().any(|m| m == &normalized) {
                matches.push(normalized);
            }
        }

        matches
    }

    /// Aktif işlem çiftini doğrudan belirler (listede yoksa havuza ekler).
    pub fn set_symbol(&mut self, raw_symbol: &str) -> Option<String> {
        let normalized = Self::normalize_symbol_input(raw_symbol)?;
        if let Some(idx) = self
            .available_symbols
            .iter()
            .position(|s| s == &normalized)
        {
            self.symbol_index = idx;
        } else {
            self.available_symbols.push(normalized.clone());
            self.symbol_index = self.available_symbols.len() - 1;
        }
        self.symbol = normalized.clone();
        Some(normalized)
    }

    /// `[f]` tuşuna basıldığında sıradaki balina filtre eşiğine geçer.
    pub fn next_threshold(&mut self) -> f64 {
        self.threshold_index = (self.threshold_index + 1) % self.available_thresholds.len();
        self.threshold_usd = self.available_thresholds[self.threshold_index];
        self.threshold_usd
    }

    /// `[a]` tuşuna basıldığında otomatik kalibrasyon ile manuel mod arasında geçiş yapar.
    pub fn toggle_threshold_mode(&mut self) -> ThresholdMode {
        self.threshold_mode = self.threshold_mode.toggle();
        self.threshold_mode
    }

    /// `[b]` tuşuna basıldığında taktik sesli/görsel alarm sistemini açar veya kapatır.
    pub fn toggle_alarm(&mut self) -> bool {
        self.alarm_enabled = !self.alarm_enabled;
        self.alarm_enabled
    }

    /// Faz 22: `[k]` modalı içinde `[v]` tuşuyla başlangıç kasa sermayesini (`$100 -> $300 -> $1,000`) değiştirir.
    pub fn next_vault_preset(&mut self) -> f64 {
        if self.vault_presets_usd.is_empty() {
            return self.initial_vault_usd;
        }
        self.vault_preset_index = (self.vault_preset_index + 1) % self.vault_presets_usd.len();
        self.initial_vault_usd = self.vault_presets_usd[self.vault_preset_index];
        self.initial_vault_usd
    }

    /// Aktif filtre eşiğini okunabilir metin olarak döndürür (örn. "$100k [OTO]", "$250k [MAN]").
    pub fn formatted_threshold(&self) -> String {
        let val_str = if self.threshold_usd >= 1_000_000.0 {
            format!("${:.0}M", self.threshold_usd / 1_000_000.0)
        } else {
            format!("${:.0}k", self.threshold_usd / 1_000.0)
        };
        format!("{} [{}]", val_str, self.threshold_mode.label_tr())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_expanded_popular_symbol_pool_and_navigation() {
        let mut cfg = AppConfig::default();
        assert!(
            cfg.available_symbols.len() >= 30,
            "En az 30 popüler parite bulunmalı"
        );
        assert_eq!(cfg.symbol, "BTCUSDT");
        assert_eq!(cfg.next_symbol(), "ETHUSDT");
        assert_eq!(cfg.prev_symbol(), "BTCUSDT");
        // İlk elemandan geriye gidildiğinde son elemana sarmalı (wrap-around)
        assert_eq!(cfg.prev_symbol(), "FILUSDT");
    }

    #[test]
    fn test_normalize_and_filter_custom_symbols() {
        let mut cfg = AppConfig::default();
        assert_eq!(
            AppConfig::normalize_symbol_input("pepe").as_deref(),
            Some("PEPEUSDT")
        );
        assert_eq!(
            AppConfig::normalize_symbol_input("SOLUSDT").as_deref(),
            Some("SOLUSDT")
        );

        // Listede olan bir sembolü filtreleme
        let pepe_matches = cfg.filter_symbols("pepe");
        assert_eq!(pepe_matches.first().map(String::as_str), Some("PEPEUSDT"));

        // Listede olan bir sembolü ("ena") filtreleme ve seçme
        let ena_matches = cfg.filter_symbols("ena");
        assert!(ena_matches.contains(&"ENAUSDT".to_string()));

        let selected = cfg.set_symbol("ena").expect("ENAUSDT seçilebilmeli");
        assert_eq!(selected, "ENAUSDT");
        assert_eq!(cfg.symbol, "ENAUSDT");

        // Listede olmayan tamamen özel bir sembolü ("portal") filtreleme ve seçme
        let portal_matches = cfg.filter_symbols("portal");
        assert!(portal_matches.contains(&"PORTALUSDT".to_string()));
        let custom_selected = cfg.set_symbol("portal").expect("PORTALUSDT seçilebilmeli");
        assert_eq!(custom_selected, "PORTALUSDT");
        assert_eq!(cfg.symbol, "PORTALUSDT");
    }

    #[test]
    fn test_exchange_cycle_and_symbol_formatting() {
        let mut cfg = AppConfig::default();
        assert_eq!(cfg.exchange, Exchange::Binance);
        assert_eq!(cfg.exchange.format_symbol("BTCUSDT"), "BTCUSDT");

        assert_eq!(cfg.next_exchange(), Exchange::Bybit);
        assert_eq!(cfg.exchange.format_symbol("BTCUSDT"), "BTCUSDT");

        assert_eq!(cfg.next_exchange(), Exchange::Okx);
        assert_eq!(cfg.exchange.format_symbol("BTCUSDT"), "BTC-USDT");

        assert_eq!(cfg.next_exchange(), Exchange::Coinbase);
        assert_eq!(cfg.exchange.format_symbol("BTCUSDT"), "BTC-USD");

        assert_eq!(cfg.next_exchange(), Exchange::Binance);
    }

    #[test]
    fn test_alarm_config_default_and_toggle() {
        let mut cfg = AppConfig::default();
        assert!(cfg.alarm_enabled);
        assert_eq!(cfg.alarm_base_cooldown_ms, 15_000);
        assert!(!cfg.toggle_alarm());
        assert!(!cfg.alarm_enabled);
        assert!(cfg.toggle_alarm());
        assert!(cfg.alarm_enabled);
    }

    #[test]
    fn test_vault_presets_and_2x_compounding_config() {
        let mut cfg = AppConfig::default();
        assert!((cfg.initial_vault_usd - 100.0).abs() < 1e-6);
        assert_eq!(cfg.target_days_2x, 60);
        assert!((cfg.max_effective_leverage - 3.0).abs() < 1e-6);
        assert!((cfg.max_fee_erosion_pct - 20.0).abs() < 1e-6);
        assert!((cfg.daily_loss_circuit_breaker_pct - 3.0).abs() < 1e-6);
        assert!((cfg.daily_compound_target_pct - 1.16).abs() < 1e-6);

        assert!((cfg.next_vault_preset() - 300.0).abs() < 1e-6);
        assert!((cfg.next_vault_preset() - 1_000.0).abs() < 1e-6);
        assert!((cfg.next_vault_preset() - 100.0).abs() < 1e-6);
    }
}
