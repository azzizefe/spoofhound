use std::{
    fs::{self, OpenOptions},
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::detector::{format_usd_compact, AnomalyKind, AnomalyRecord, Side, WhaleFingerprint, WhaleSignatureKind};

/// Varsayılan CSV anomali kayıt dosyası yolu.
pub const DEFAULT_CSV_LOG_PATH: &str = "logs/anomalies.csv";

/// Varsayılan JSONL (Replay) anomali kayıt dosyası yolu.
pub const DEFAULT_JSONL_LOG_PATH: &str = "logs/anomalies.jsonl";

/// CSV dosyası başlık satırı.
const CSV_HEADER: &str = "timestamp,exchange,symbol,anomaly_type,side,price,primary_qty,secondary_qty,notional_usd,duration_ms,fill_rate_pct,headline,signature,confidence_pct\n";

/// Canlı oturum boyunca yakalanan anomalilerin kümülatif istatistik özeti.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SessionStats {
    pub spoof_count: usize,
    pub iceberg_count: usize,
    pub obi_shift_count: usize,
    pub sweep_count: usize,
    pub total_spoof_usd: f64,
    pub total_iceberg_usd: f64,
    pub total_sweep_usd: f64,
}

impl SessionStats {
    /// Yeni yakalanan bir anomaliyi oturum istatistiklerine ekler.
    pub fn record_anomaly(&mut self, record: &AnomalyRecord) {
        match &record.kind {
            AnomalyKind::Spoof { notional_usd, .. } => {
                self.spoof_count += 1;
                if notional_usd.is_finite() && *notional_usd > 0.0 {
                    self.total_spoof_usd += *notional_usd;
                }
            }
            AnomalyKind::Iceberg {
                price,
                executed_qty,
                ..
            } => {
                self.iceberg_count += 1;
                let notional = price * executed_qty;
                if notional.is_finite() && notional > 0.0 {
                    self.total_iceberg_usd += notional;
                }
            }
            AnomalyKind::ObiShift { .. } => {
                self.obi_shift_count += 1;
            }
            AnomalyKind::MarketSweep { total_usd, .. } => {
                self.sweep_count += 1;
                if total_usd.is_finite() && *total_usd > 0.0 {
                    self.total_sweep_usd += *total_usd;
                }
            }
        }
    }

    /// Tüm istatistik sayaçlarını sıfırlar.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Sağ panelde gösterilecek tek satırlık özet metni üretir.
    pub fn summary_line(&self, recording_enabled: bool) -> String {
        let rec_tag = if recording_enabled {
            "AKTİF"
        } else {
            "KAPALI"
        };
        format!(
            "👻 Spoof: {} ({}) │ 🧊 Ice: {} │ 💥 Sweep: {} │ 💾 Kayıt: {}",
            self.spoof_count,
            format_usd_compact(self.total_spoof_usd),
            self.iceberg_count,
            self.sweep_count,
            rec_tag
        )
    }
}

/// Diske (`JSONL` ve `CSV`) yazılan ve `Replay` modunda geri okunan yapılandırılmış anomali kaydı.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PersistedAnomalyEntry {
    pub timestamp: String,
    pub exchange: String,
    pub symbol: String,
    pub anomaly_type: String,
    pub side: String,
    pub price: f64,
    pub primary_qty: f64,
    pub secondary_qty: f64,
    pub notional_usd: f64,
    pub duration_ms: u64,
    pub fill_rate_pct: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<WhaleFingerprint>,
}

impl PersistedAnomalyEntry {
    /// Çalışma zamanındaki `AnomalyRecord` nesnesini diske kaydedilebilir yapıya dönüştürür.
    pub fn from_record(exchange: &str, symbol: &str, record: &AnomalyRecord) -> Self {
        let fingerprint = record.fingerprint.clone();

        match &record.kind {
            AnomalyKind::Spoof {
                side,
                price,
                pulled_qty,
                notional_usd,
                duration_ms,
                fill_rate_pct,
            } => Self {
                timestamp: record.timestamp.clone(),
                exchange: exchange.to_string(),
                symbol: symbol.to_string(),
                anomaly_type: "SPOOF".to_string(),
                side: side.as_str().to_string(),
                price: *price,
                primary_qty: *pulled_qty,
                secondary_qty: 0.0,
                notional_usd: *notional_usd,
                duration_ms: *duration_ms,
                fill_rate_pct: *fill_rate_pct,
                fingerprint,
            },
            AnomalyKind::Iceberg {
                side,
                price,
                visible_qty,
                executed_qty,
            } => Self {
                timestamp: record.timestamp.clone(),
                exchange: exchange.to_string(),
                symbol: symbol.to_string(),
                anomaly_type: "ICEBERG".to_string(),
                side: side.as_str().to_string(),
                price: *price,
                primary_qty: *visible_qty,
                secondary_qty: *executed_qty,
                notional_usd: price * executed_qty,
                duration_ms: 0,
                fill_rate_pct: 100.0,
                fingerprint,
            },
            AnomalyKind::ObiShift {
                previous_obi,
                current_obi,
            } => Self {
                timestamp: record.timestamp.clone(),
                exchange: exchange.to_string(),
                symbol: symbol.to_string(),
                anomaly_type: "OBI_SHIFT".to_string(),
                side: if *current_obi >= 0.0 {
                    "BID".to_string()
                } else {
                    "ASK".to_string()
                },
                price: 0.0,
                primary_qty: *previous_obi,
                secondary_qty: *current_obi,
                notional_usd: 0.0,
                duration_ms: 0,
                fill_rate_pct: 0.0,
                fingerprint,
            },
            AnomalyKind::MarketSweep {
                side,
                price_start,
                price_end,
                total_qty,
                total_usd,
                duration_ms,
                level_count,
            } => Self {
                timestamp: record.timestamp.clone(),
                exchange: exchange.to_string(),
                symbol: symbol.to_string(),
                anomaly_type: "MARKET_SWEEP".to_string(),
                side: side.as_str().to_string(),
                price: *price_start,
                primary_qty: *total_qty,
                secondary_qty: *price_end,
                notional_usd: *total_usd,
                duration_ms: *duration_ms,
                fill_rate_pct: *level_count as f64,
                fingerprint,
            },
        }
    }

    /// Diskten okunan kaydı tekrar TUI'de gösterilebilecek `AnomalyRecord` yapısına dönüştürür.
    pub fn to_anomaly_record(&self) -> AnomalyRecord {
        let parsed_side = if self.side.eq_ignore_ascii_case("BID") {
            Side::Bid
        } else {
            Side::Ask
        };

        let kind = match self.anomaly_type.as_str() {
            "SPOOF" => AnomalyKind::Spoof {
                side: parsed_side,
                price: self.price,
                pulled_qty: self.primary_qty,
                notional_usd: self.notional_usd,
                duration_ms: self.duration_ms,
                fill_rate_pct: self.fill_rate_pct,
            },
            "ICEBERG" => AnomalyKind::Iceberg {
                side: parsed_side,
                price: self.price,
                visible_qty: self.primary_qty,
                executed_qty: self.secondary_qty,
            },
            "MARKET_SWEEP" => AnomalyKind::MarketSweep {
                side: parsed_side,
                price_start: self.price,
                price_end: self.secondary_qty,
                total_qty: self.primary_qty,
                total_usd: self.notional_usd,
                duration_ms: self.duration_ms,
                level_count: self.fill_rate_pct.round() as usize,
            },
            _ => AnomalyKind::ObiShift {
                previous_obi: self.primary_qty,
                current_obi: self.secondary_qty,
            },
        };

        AnomalyRecord {
            timestamp: self.timestamp.clone(),
            kind,
            fingerprint: self.fingerprint.clone(),
        }
    }

    /// Tek bir CSV satırı üretir.
        pub fn to_csv_row(&self, headline: &str) -> String {
        let safe_headline = headline
            .replace(',', ";")
            .replace(['\r', '\n'], " ")
            .replace('"', "\"\"");
        let sig_str = self.fingerprint.as_ref().map(|f| f.signature.as_str()).unwrap_or("-");
        let conf_str = self.fingerprint.as_ref().map(|f| f.confidence_pct.to_string()).unwrap_or_else(|| "-".to_string());
        format!(
            "{},{},{},{},{},{:.4},{:.4},{:.4},{:.2},{},{:.2},\"{}\",{},{}
",
            self.timestamp,
            self.exchange,
            self.symbol,
            self.anomaly_type,
            self.side,
            self.price,
            self.primary_qty,
            self.secondary_qty,
            self.notional_usd,
            self.duration_ms,
            self.fill_rate_pct,
            safe_headline,
            sig_str,
            conf_str
        )
    }
}

/// Gerçek zamanlı CSV / JSONL anomali kaydedicisi ve Geri Sarma (Replay) yöneticisi.
#[derive(Debug, Clone)]
pub struct AnomalyRecorder {
    pub enabled: bool,
    pub csv_path: PathBuf,
    pub jsonl_path: PathBuf,
    pub stats: SessionStats,
    pub persisted_count: usize,
}

impl Default for AnomalyRecorder {
    fn default() -> Self {
        Self::new()
    }
}

impl AnomalyRecorder {
    pub fn new() -> Self {
        Self {
            // Birim testlerinde çalışma dizinine dosya yazmamak için varsayılan olarak kapalı,
            // gerçek çalışmada (`cargo run`) varsayılan olarak açık başlar.
            enabled: !cfg!(test),
            csv_path: PathBuf::from(DEFAULT_CSV_LOG_PATH),
            jsonl_path: PathBuf::from(DEFAULT_JSONL_LOG_PATH),
            stats: SessionStats::default(),
            persisted_count: 0,
        }
    }

    /// Özel dosya yolları ile aktif bir kaydedici oluşturur.
    pub fn with_paths(csv_path: impl Into<PathBuf>, jsonl_path: impl Into<PathBuf>) -> Self {
        Self {
            enabled: true,
            csv_path: csv_path.into(),
            jsonl_path: jsonl_path.into(),
            stats: SessionStats::default(),
            persisted_count: 0,
        }
    }

    /// `[w]` tuşu ile disk kaydını açıp kapatır ve güncel durumu döndürür.
    pub fn toggle(&mut self) -> bool {
        self.enabled = !self.enabled;
        self.enabled
    }

    /// Yakalanan bir anomaliyi oturum istatistiklerine işler ve kayıt aktifse CSV + JSONL dosyalarına yazar.
    pub fn record(&mut self, exchange: &str, symbol: &str, record: &AnomalyRecord) -> Result<()> {
        self.stats.record_anomaly(record);

        if !self.enabled {
            return Ok(());
        }

        let entry = PersistedAnomalyEntry::from_record(exchange, symbol, record);
        self.append_csv(&entry, &record.kind.headline())?;
        self.append_jsonl(&entry)?;
        self.persisted_count += 1;
        Ok(())
    }

    /// Varsayılan `jsonl_path` dosyasından geçmiş anomali kayıtlarını geri yükler (Replay).
    pub fn load_replay(&self) -> Result<Vec<AnomalyRecord>> {
        Self::load_replay_from_path(&self.jsonl_path)
    }

    /// Belirtilen JSONL dosyasından geçmiş anomali kayıtlarını okuyup `Vec<AnomalyRecord>` döndürür.
    pub fn load_replay_from_path(path: impl AsRef<Path>) -> Result<Vec<AnomalyRecord>> {
        let path_ref = path.as_ref();
        let file = fs::File::open(path_ref).with_context(|| {
            format!(
                "Replay dosyası bulunamadı veya açılamadı: {}",
                path_ref.display()
            )
        })?;
        let reader = BufReader::new(file);
        let mut records = Vec::new();

        for line_res in reader.lines() {
            let line = line_res?;
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Ok(entry) = serde_json::from_str::<PersistedAnomalyEntry>(trimmed) {
                records.push(entry.to_anomaly_record());
            }
        }

        Ok(records)
    }

    fn append_csv(&self, entry: &PersistedAnomalyEntry, headline: &str) -> Result<()> {
        if let Some(parent) = self.csv_path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }

        let needs_header = !self.csv_path.exists()
            || fs::metadata(&self.csv_path)
                .map(|m| m.len() == 0)
                .unwrap_or(true);

        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.csv_path)
            .context("CSV anomali dosyası açılamadı")?;

        if needs_header {
            file.write_all(CSV_HEADER.as_bytes())?;
        }
        let row = entry.to_csv_row(headline);
        file.write_all(row.as_bytes())?;
        Ok(())
    }

    fn append_jsonl(&self, entry: &PersistedAnomalyEntry) -> Result<()> {
        if let Some(parent) = self.jsonl_path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }

        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.jsonl_path)
            .context("JSONL anomali dosyası açılamadı")?;

        let serialized = serde_json::to_string(entry)?;
        writeln!(file, "{serialized}")?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn test_recorder_persists_csv_and_jsonl_and_replays_accurately() {
        let unique_suffix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let temp_dir = std::env::temp_dir().join(format!("spoofhound_test_{unique_suffix}"));
        let csv_path = temp_dir.join("anomalies.csv");
        let jsonl_path = temp_dir.join("anomalies.jsonl");

        let mut recorder = AnomalyRecorder::with_paths(&csv_path, &jsonl_path);

        let spoof_record = AnomalyRecord {
            timestamp: "01:02:11.402".to_string(),
            kind: AnomalyKind::Spoof {
                side: Side::Ask,
                price: 68_445.0,
                pulled_qty: 142.5,
                notional_usd: 9_753_412.5,
                duration_ms: 320,
                fill_rate_pct: 0.0,
            },
            fingerprint: Some(WhaleFingerprint {
                signature: WhaleSignatureKind::HftMarketMaker,
                confidence_pct: 92,
                cancel_to_fill_ratio: 80.0,
                spread_offset_bps: 4.2,
                size_variance_norm: 0.05,
            }),
        };
        let iceberg_record = AnomalyRecord {
            timestamp: "01:01:45.110".to_string(),
            kind: AnomalyKind::Iceberg {
                side: Side::Bid,
                price: 68_439.5,
                visible_qty: 2.1,
                executed_qty: 38.4,
            },
            fingerprint: None,
        };

        recorder
            .record("BINANCE", "BTCUSDT", &spoof_record)
            .expect("Spoof kaydı diske yazılmalı");
        recorder
            .record("BYBIT", "BTCUSDT", &iceberg_record)
            .expect("Iceberg kaydı diske yazılmalı");

        assert_eq!(recorder.persisted_count, 2);
        assert_eq!(recorder.stats.spoof_count, 1);
        assert_eq!(recorder.stats.iceberg_count, 1);
        assert!(recorder.stats.total_spoof_usd > 9_700_000.0);

        // CSV dosyasının başlık ve 2 veri satırı içerdiğini doğrula
        let csv_content = fs::read_to_string(&csv_path).expect("CSV okunabilmeli");
        assert!(csv_content.starts_with("timestamp,exchange,symbol,anomaly_type"));
        assert_eq!(csv_content.lines().count(), 3);

        // JSONL dosyasından Replay ile geri yükle ve orijinal kayıtlarla birebir eşleştiğini doğrula
        let replayed = recorder
            .load_replay()
            .expect("JSONL Replay okuması başarılı olmalı");
        assert_eq!(replayed.len(), 2);
        assert_eq!(replayed[0], spoof_record);
        assert_eq!(replayed[1], iceberg_record);

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_csv_quote_escaping_and_obi_shift_roundtrip() {
        let obi_record = AnomalyRecord {
            timestamp: "02:15:00.100".to_string(),
            kind: AnomalyKind::ObiShift {
                previous_obi: 0.52,
                current_obi: -0.68,
            },
            fingerprint: None,
        };
        let entry = PersistedAnomalyEntry::from_record("OKX", "SOLUSDT", &obi_record);
        assert_eq!(entry.anomaly_type, "OBI_SHIFT");
        assert_eq!(entry.to_anomaly_record(), obi_record);

        let csv_row = entry.to_csv_row(r#"⚖️ ANİ "OBI" KAYMASI, TEST"#);
        assert!(
            csv_row.contains(r#""⚖️ ANİ ""OBI"" KAYMASI; TEST""#),
            "CSV çift tırnak ve virgül kaçırma (escaping) kurallarına uymalı"
        );
    }
}

