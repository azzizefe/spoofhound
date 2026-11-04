use std::{collections::VecDeque, time::Duration};

use anyhow::{Context, Result};
use futures_util::{SinkExt, StreamExt};
use reqwest::Client;
use serde::Deserialize;
use serde_json::Value;
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;
use tokio_tungstenite::{connect_async, tungstenite::protocol::Message};

use crate::config::{Exchange, StreamTarget};

/// Binance birleşik WebSocket uç noktaları (birincil ve yedek)
const WS_ENDPOINTS: &[&str] = &[
    "wss://stream.binance.com:9443/stream",
    "wss://data-stream.binance.vision/stream",
];

/// Binance REST API uç noktaları (birincil ve yedek)
const REST_ENDPOINTS: &[&str] = &[
    "https://api.binance.com/api/v3/depth",
    "https://data-api.binance.vision/api/v3/depth",
];

/// Bybit Spot V5 Public WebSocket uç noktası (Sıfır API Anahtarı)
const BYBIT_WS_ENDPOINT: &str = "wss://stream.bybit.com/v5/public/spot";

/// OKX V5 Public WebSocket uç noktası (Sıfır API Anahtarı)
const OKX_WS_ENDPOINT: &str = "wss://ws.okx.com:8443/ws/v5/public";

/// Coinbase Exchange Public WebSocket ve REST uç noktaları (Sıfır API Anahtarı)
const COINBASE_WS_ENDPOINT: &str = "wss://ws-feed.exchange.coinbase.com";
const COINBASE_REST_ENDPOINT: &str = "https://api.exchange.coinbase.com/products";

/// Başlangıç REST Snapshot derinlik limiti
const SNAPSHOT_LIMIT: u16 = 1000;

///WebSocket okuma zaman aşımı süresi
const WS_READ_TIMEOUT: Duration = Duration::from_secs(15);

/// Faz 24: Arka plan Pre-Pump & Hacim İvmesi Tarayıcısının (`[m]`) izlediği 24 ana parite havuzu.
pub const SCANNER_WATCHLIST_SYMBOLS: &[&str] = &[
    "BTCUSDT",
    "ETHUSDT",
    "SOLUSDT",
    "BNBUSDT",
    "XRPUSDT",
    "DOGEUSDT",
    "SUIUSDT",
    "PEPEUSDT",
    "AVAXUSDT",
    "LINKUSDT",
    "WIFUSDT",
    "TAOUSDT",
    "FETUSDT",
    "RENDERUSDT",
    "NEARUSDT",
    "APTUSDT",
    "ARBUSDT",
    "OPUSDT",
    "INJUSDT",
    "ENAUSDT",
    "PENDLEUSDT",
    "ONDOUSDT",
    "AAVEUSDT",
    "UNIUSDT",
];

/// Faz 24: "FOMO Korumalı" Patlama Öncesi Sıkışma & Hacim İvmesi Tarayıcı Durumu (`[m]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrePumpRadarStatus {
    /// 3 Altın Kriter sağlandı (`RVOL >= 2.5x`, `|ΔP| <= %4.5` sıkışma, `Spread <= 4.0 bps`)
    EarlyAccumulation,
    /// Fiyat çoktan uçmuş (`|ΔP| >= %6.5`) -> Çıkış likiditesi (Exit Liquidity) / FOMO tuzağı!
    OverextendedFomo,
    /// Anlık makas çok açık (`Spread > 4.0 bps`) -> Kayma (Slippage) riski yüksek!
    WideSpreadIlliquid,
    /// Normal seyir / hacim ivmesi bekleniyor
    NeutralConsolidation,
}

impl PrePumpRadarStatus {
    /// `[m]` modalında her coinin yanında gösterilecek Türkçe durum etiketini döndürür.
    pub fn label_tr(&self) -> &'static str {
        match self {
            PrePumpRadarStatus::EarlyAccumulation => "🔥 ERKEN BİRİKİM (Girilebilir)",
            PrePumpRadarStatus::OverextendedFomo => "⚠️ AŞIRI UZAMIŞ (FOMO Riski - Uzak Dur)",
            PrePumpRadarStatus::WideSpreadIlliquid => "⛔ SIĞ TAHTA (Spread > 4 bps - Girme)",
            PrePumpRadarStatus::NeutralConsolidation => "⚖️ NÖTR SIKIŞMA (İzleniyor)",
        }
    }
}

/// Faz 24: Tek bir paritenin Patlama Öncesi Birikim (Pre-Breakout Ignition) ve Likidite Kalitesi özeti.
#[derive(Debug, Clone, PartialEq)]
pub struct PrePumpRadarCandidate {
    pub symbol: String,
    pub last_price: f64,
    pub price_change_pct: f64,
    pub quote_volume_usd: f64,
    /// Ortalama/medyan hacme göre bağıl hacim ivmesi çarpanı (`RVOL`, örn. `3.2x`)
    pub rvol_ratio: f64,
    /// Anlık En İyi Alış-Satış makası (`bps`)
    pub spread_bps: f64,
    /// FOMO ve likidite filtresinden geçmiş sıralama puanı (`0..=100`)
    pub ignition_score: u8,
    pub status: PrePumpRadarStatus,
}

impl PrePumpRadarCandidate {
    /// 3 Altın Kriteri (`RVOL >= 2.5x`, `|ΔP| <= %4.5` sıkışma, `Spread <= 4.0 bps`) ve
    /// FOMO filtresini (`|ΔP| >= %6.5`) değerlendirerek adayı sınıflandırır.
    pub fn evaluate(
        symbol: String,
        last_price: f64,
        price_change_pct: f64,
        quote_volume_usd: f64,
        baseline_volume_usd: f64,
        best_bid: f64,
        best_ask: f64,
    ) -> Self {
        let mid = if best_bid > 0.0 && best_ask >= best_bid {
            (best_bid + best_ask) * 0.5
        } else {
            last_price.max(1e-9)
        };
        let spread_bps = if best_bid > 0.0 && best_ask >= best_bid && mid > 0.0 {
            (((best_ask - best_bid) / mid) * 10_000.0).max(0.1)
        } else {
            99.9
        };
        let rvol_ratio = (quote_volume_usd / baseline_volume_usd.max(1.0)).clamp(0.1, 25.0);
        let abs_change = price_change_pct.abs();

        let (status, ignition_score) = if abs_change >= 6.5 {
            // Çoktan %6.5+ uçmuş coini "Sıcak Fırsat" diye önermek FOMO / Exit Liquidity tuzağıdır!
            let penalty_score = (35.0 - (abs_change - 6.5).min(20.0)) as u8;
            (PrePumpRadarStatus::OverextendedFomo, penalty_score)
        } else if spread_bps > 4.0 {
            // Makası > 4.0 bps olan sığ tahta girdiğin saniye kaymadan zarar yazdırır!
            (PrePumpRadarStatus::WideSpreadIlliquid, 25)
        } else if rvol_ratio >= 2.5 && abs_change <= 4.5 && spread_bps <= 4.0 {
            // 3 ALTIN KRİTER SAĞLANDI: Hacim patlamış (RVOL >= 2.5x), fiyat henüz sıkışık (<= %4.5) ve tahta likit (<= 4.0 bps)!
            let rvol_bonus = ((rvol_ratio - 2.5) * 4.0).clamp(0.0, 14.0) as u8;
            let tight_spread_bonus = ((4.0 - spread_bps) * 1.5).clamp(0.0, 5.0) as u8;
            let score = (80u8)
                .saturating_add(rvol_bonus)
                .saturating_add(tight_spread_bonus)
                .min(99);
            (PrePumpRadarStatus::EarlyAccumulation, score)
        } else {
            let base = (45.0 + (rvol_ratio * 8.0).clamp(0.0, 25.0)) as u8;
            (PrePumpRadarStatus::NeutralConsolidation, base.min(74))
        };

        Self {
            symbol,
            last_price,
            price_change_pct,
            quote_volume_usd,
            rvol_ratio,
            spread_bps,
            ignition_score,
            status,
        }
    }
}

/// Borsadan gelen canlı piyasa olaylarını temsil eder.
#[derive(Debug, Clone, PartialEq)]
pub enum MarketEvent {
    /// Başlangıç REST L2 Emir Defteri Snapshot verisi
    DepthSnapshot {
        symbol: String,
        last_update_id: u64,
        bids: Vec<(f64, f64)>,
        asks: Vec<(f64, f64)>,
    },
    /// 100ms WebSocket L2 Delta güncellemesi
    DepthDelta {
        symbol: String,
        first_update_id: u64,
        final_update_id: u64,
        bids: Vec<(f64, f64)>,
        asks: Vec<(f64, f64)>,
    },
    /// Gerçekleşen anlık işlem (Iceberg ve Spoof doluluk oranı tespiti için)
    Trade {
        symbol: String,
        price: f64,
        quantity: f64,
        is_buyer_maker: bool,
        timestamp_ms: u64,
    },
    /// Çapraz Borsa (Lead-Lag & Arbitraj) için saat kayması kalibreli En İyi Alış/Satış (BBO) paketi
    CrossExchangeQuote {
        exchange: Exchange,
        symbol: String,
        best_bid: f64,
        best_ask: f64,
        exchange_ts_ms: u64,
    },
    /// Faz 24: Arka plan çoklu parite FOMO korumalı Pre-Pump & RVOL tarayıcı güncellemesi (`[m]`)
    PrePumpRadarUpdate(Vec<PrePumpRadarCandidate>),
    /// Faz 37.2: Binance USDⓈ-M vadeli fonlama oranı (8 saatlik) ve bir sonraki ödeme zamanı
    FundingRate {
        symbol: String,
        funding_rate: f64,
        next_funding_time_ms: Option<u64>,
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

/// Düşük gecikmeli telemetri ve operasyonel titizlik takipçisi (Event-to-Action Latency & Health Monitor).
#[derive(Debug, Clone)]
pub struct LatencyTracker {
    /// Son ölçülen gecikme örnekleri (milisaniye cinsinden ring buffer, maks 120 örnek)
    samples: VecDeque<u64>,
    /// Toplam işlenen piyasa olayı / WebSocket paketi sayısı
    pub total_packets: u64,
    /// Düşen paket sayısı (Sıfır veri kaybı garantisi)
    pub dropped_packets: u64,
    /// Takipçinin başlatılma anı
    pub start_time: Instant,
    /// Son paket hızı hesaplama anı
    last_rate_calc: Instant,
    last_packet_count: u64,
    current_pps: f64,
    /// Son bilinen mpsc kuyruk doluluk yüzdesi (0 - 100)
    pub queue_utilization_pct: u8,
    /// En son ölçülen anlık gecikme (ms)
    pub last_latency_ms: u64,
}

impl Default for LatencyTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl LatencyTracker {
    pub const MAX_SAMPLES: usize = 120;

    pub fn new() -> Self {
        let now = Instant::now();
        Self {
            samples: VecDeque::with_capacity(Self::MAX_SAMPLES),
            total_packets: 0,
            dropped_packets: 0,
            start_time: now,
            last_rate_calc: now,
            last_packet_count: 0,
            current_pps: 0.0,
            queue_utilization_pct: 0,
            last_latency_ms: 0,
        }
    }

    /// Borsadan gelen paket zaman damgası (`exchange_ts_ms`) ile yerel zaman (`local_ts_ms`) arasındaki gecikmeyi kaydeder.
    pub fn record_exchange_event(&mut self, exchange_ts_ms: u64, local_ts_ms: u64) {
        self.total_packets = self.total_packets.saturating_add(1);
        self.update_pps();

        if exchange_ts_ms > 0 {
            let diff_ms = if local_ts_ms >= exchange_ts_ms {
                local_ts_ms - exchange_ts_ms
            } else {
                exchange_ts_ms.saturating_sub(local_ts_ms)
            };
            let latency = diff_ms.min(10_000);
            self.record_sample(latency);
        }
    }

    /// Doğrudan bir gecikme örneği ekler.
    pub fn record_sample(&mut self, latency_ms: u64) {
        self.last_latency_ms = latency_ms;
        if self.samples.len() >= Self::MAX_SAMPLES {
            self.samples.pop_front();
        }
        self.samples.push_back(latency_ms);
    }

    /// Paket sayısını artırır (gecikme verisi olmayan kontrol/durum mesajları için).
    pub fn record_packet(&mut self) {
        self.total_packets = self.total_packets.saturating_add(1);
        self.update_pps();
    }

    /// Kuyruk doluluk oranını kaydeder (kuyrukta bekleyen eleman sayısı / maksimum kapasite).
    pub fn record_buffer_health(&mut self, queue_len: usize, capacity: usize) {
        if capacity > 0 {
            let pct = (queue_len * 100 / capacity).min(100) as u8;
            self.queue_utilization_pct = pct;
        }
    }

    /// Sistem sağlık skorunu döndürür (%100 - %0).
    pub fn health_pct(&self) -> u8 {
        100u8.saturating_sub(self.queue_utilization_pct)
    }

    /// Saniyedeki anlık paket hızını (packets/sec) hesaplar.
    fn update_pps(&mut self) {
        let elapsed = self.last_rate_calc.elapsed().as_secs_f64();
        if elapsed >= 0.5 {
            let packets_diff = self.total_packets.saturating_sub(self.last_packet_count);
            self.current_pps = packets_diff as f64 / elapsed;
            self.last_rate_calc = Instant::now();
            self.last_packet_count = self.total_packets;
        }
    }

    pub fn packets_per_sec(&self) -> f64 {
        self.current_pps
    }

    /// Ortalama gecikme (ms).
    pub fn avg_latency_ms(&self) -> u64 {
        if self.samples.is_empty() {
            return self.last_latency_ms;
        }
        let sum: u64 = self.samples.iter().sum();
        sum / self.samples.len() as u64
    }

    /// P99 (99. yüzdelik dilim) kuyruk gecikmesi (ms).
    pub fn p99_latency_ms(&self) -> u64 {
        if self.samples.is_empty() {
            return self.last_latency_ms;
        }
        let mut sorted: Vec<u64> = self.samples.iter().copied().collect();
        sorted.sort_unstable();
        let idx = ((sorted.len() as f64 * 0.99).ceil() as usize).saturating_sub(1);
        let idx = idx.min(sorted.len() - 1);
        sorted[idx]
    }

    /// Minimum gecikme (ms).
    pub fn min_latency_ms(&self) -> u64 {
        self.samples.iter().copied().min().unwrap_or(self.last_latency_ms)
    }

    /// Maksimum gecikme (ms).
    pub fn max_latency_ms(&self) -> u64 {
        self.samples.iter().copied().max().unwrap_or(self.last_latency_ms)
    }

    /// Header bar için minimalist rozet:
    /// Örn: `⏱️ 24ms (P99: 42ms) │ Sağlık: %100`
    pub fn formatted_header_badge(&self) -> String {
        let avg = self.avg_latency_ms();
        let p99 = self.p99_latency_ms();
        let health = self.health_pct();
        if avg == 0 && p99 == 0 {
            format!("⏱️ Gecikme: <1ms │ Sağlık: %{}", health)
        } else {
            format!("⏱️ {}ms (P99: {}ms) │ Sağlık: %{}", avg, p99, health)
        }
    }
}

/// Binance birleşik akış (`/stream?streams=...`) zarf modeli
#[derive(Debug, Deserialize)]
struct CombinedStreamEnvelope {
    #[serde(rename = "stream", default)]
    _stream: serde::de::IgnoredAny,
    data: WsStreamPayload,
}

/// WebSocket üzerinden gelen olay tipleri (`depthUpdate` veya `aggTrade`)
#[derive(Debug, Deserialize)]
#[serde(tag = "e")]
enum WsStreamPayload {
    #[serde(rename = "depthUpdate")]
    DepthUpdate(WsDepthUpdate),
    #[serde(rename = "aggTrade")]
    AggTrade(WsAggTrade),
}

/// `<symbol>@depth@100ms` WebSocket mesaj modeli
#[derive(Debug, Deserialize)]
struct WsDepthUpdate {
    #[serde(rename = "s")]
    symbol: String,
    #[serde(rename = "U")]
    first_update_id: u64,
    #[serde(rename = "u")]
    final_update_id: u64,
    #[serde(rename = "b")]
    bids: Vec<[String; 2]>,
    #[serde(rename = "a")]
    asks: Vec<[String; 2]>,
}

/// `<symbol>@aggTrade` WebSocket mesaj modeli
#[derive(Debug, Deserialize)]
struct WsAggTrade {
    #[serde(rename = "s")]
    symbol: String,
    #[serde(rename = "p")]
    price: String,
    #[serde(rename = "q")]
    quantity: String,
    #[serde(rename = "T")]
    trade_time: u64,
    #[serde(rename = "m")]
    is_buyer_maker: bool,
}

/// Fiyat ve miktar dizilerini (`[String; 2]`) güvenli bir şekilde `(f64, f64)` çiftlerine dönüştürür.
pub fn parse_price_levels(raw: &[[String; 2]]) -> Vec<(f64, f64)> {
    raw.iter()
        .filter_map(|pair| {
            let price = pair[0].parse::<f64>().ok()?;
            let qty = pair[1].parse::<f64>().ok()?;
            if price.is_finite() && price > 0.0 && qty.is_finite() && qty >= 0.0 {
                Some((price, qty))
            } else {
                None
            }
        })
        .collect()
}

/// Çok elemanlı dizilerden (`["fiyat", "miktar", ...]`) `(f64, f64)` çiftlerini ayrıştırır (OKX / Coinbase için).
fn parse_flexible_levels(arr: &[Value]) -> Vec<(f64, f64)> {
    arr.iter()
        .filter_map(|row| {
            let items = row.as_array()?;
            let price = items.first()?.as_str()?.parse::<f64>().ok()?;
            let qty = items.get(1)?.as_str()?.parse::<f64>().ok()?;
            if price.is_finite() && price > 0.0 && qty.is_finite() && qty >= 0.0 {
                Some((price, qty))
            } else {
                None
            }
        })
        .collect()
}

/// WebSocket üzerinden gelen birleşik zarf veya doğrudan olay mesajını temsil eden
/// tip güvenli (untagged) enum.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum WsIncomingMessage {
    Combined(CombinedStreamEnvelope),
    Direct(WsStreamPayload),
}

/// Ham Binance WebSocket JSON metnini ayrıştırıp `MarketEvent` üretir.
pub fn parse_ws_message(text: &str) -> Result<Option<MarketEvent>> {
    let incoming: WsIncomingMessage = match serde_json::from_str(text) {
        Ok(msg) => msg,
        Err(_) => return Ok(None),
    };

    let payload = match incoming {
        WsIncomingMessage::Combined(envelope) => envelope.data,
        WsIncomingMessage::Direct(direct) => direct,
    };

    match payload {
        WsStreamPayload::DepthUpdate(depth) => Ok(Some(MarketEvent::DepthDelta {
            symbol: depth.symbol,
            first_update_id: depth.first_update_id,
            final_update_id: depth.final_update_id,
            bids: parse_price_levels(&depth.bids),
            asks: parse_price_levels(&depth.asks),
        })),
        WsStreamPayload::AggTrade(trade) => {
            let price = trade
                .price
                .parse::<f64>()
                .context("aggTrade fiyat alanı f64'e dönüştürülemedi")?;
            let quantity = trade
                .quantity
                .parse::<f64>()
                .context("aggTrade miktar alanı f64'e dönüştürülemedi")?;

            if !price.is_finite() || price <= 0.0 || !quantity.is_finite() || quantity <= 0.0 {
                return Ok(None);
            }

            Ok(Some(MarketEvent::Trade {
                symbol: trade.symbol,
                price,
                quantity,
                is_buyer_maker: trade.is_buyer_maker,
                timestamp_ms: trade.trade_time,
            }))
        }
    }
}

/// **Bybit V5 Public WebSocket** (`orderbook.50.<SYM>` ve `publicTrade.<SYM>`) mesajlarını ayrıştırır.
pub fn parse_bybit_ws_message(
    text: &str,
    canonical_symbol: &str,
    seq_id: &mut u64,
) -> Result<Vec<MarketEvent>> {
    let root: Value = match serde_json::from_str(text) {
        Ok(v) => v,
        Err(_) => return Ok(Vec::new()),
    };

    let Some(topic) = root.get("topic").and_then(Value::as_str) else {
        return Ok(Vec::new());
    };
    let msg_type = root.get("type").and_then(Value::as_str).unwrap_or("");
    let Some(data) = root.get("data") else {
        return Ok(Vec::new());
    };

    let mut events = Vec::new();

    if topic.starts_with("orderbook.") {
        let bids = data
            .get("b")
            .and_then(Value::as_array)
            .map(|a| parse_flexible_levels(a))
            .unwrap_or_default();
        let asks = data
            .get("a")
            .and_then(Value::as_array)
            .map(|a| parse_flexible_levels(a))
            .unwrap_or_default();

        if msg_type == "snapshot" || *seq_id == 0 {
            *seq_id = 1;
            events.push(MarketEvent::DepthSnapshot {
                symbol: canonical_symbol.to_string(),
                last_update_id: *seq_id,
                bids,
                asks,
            });
        } else {
            *seq_id = seq_id.saturating_add(1);
            events.push(MarketEvent::DepthDelta {
                symbol: canonical_symbol.to_string(),
                first_update_id: *seq_id,
                final_update_id: *seq_id,
                bids,
                asks,
            });
        }
    } else if topic.starts_with("publicTrade.") {
        if let Some(trades) = data.as_array() {
            for t in trades {
                let Some(price) = t.get("p").and_then(Value::as_str).and_then(|s| s.parse::<f64>().ok()) else {
                    continue;
                };
                let Some(quantity) = t.get("v").and_then(Value::as_str).and_then(|s| s.parse::<f64>().ok()) else {
                    continue;
                };
                if !price.is_finite() || price <= 0.0 || !quantity.is_finite() || quantity <= 0.0 {
                    continue;
                }
                let side = t.get("S").and_then(Value::as_str).unwrap_or("Buy");
                // Bybit: S == "Sell" -> Taker satış emri, tahtada bekleyen Bid (Alıcı) emrine çarptı
                let is_buyer_maker = side.eq_ignore_ascii_case("Sell");
                let timestamp_ms = t.get("T").and_then(Value::as_u64).unwrap_or(0);

                events.push(MarketEvent::Trade {
                    symbol: canonical_symbol.to_string(),
                    price,
                    quantity,
                    is_buyer_maker,
                    timestamp_ms,
                });
            }
        }
    }

    Ok(events)
}

/// **OKX V5 Public WebSocket** (`books` / `books5` ve `trades`) mesajlarını ayrıştırır.
pub fn parse_okx_ws_message(
    text: &str,
    canonical_symbol: &str,
    seq_id: &mut u64,
) -> Result<Vec<MarketEvent>> {
    let root: Value = match serde_json::from_str(text) {
        Ok(v) => v,
        Err(_) => return Ok(Vec::new()),
    };

    let Some(channel) = root
        .get("arg")
        .and_then(|a| a.get("channel"))
        .and_then(Value::as_str)
    else {
        return Ok(Vec::new());
    };
    let Some(data_arr) = root.get("data").and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    let action = root.get("action").and_then(Value::as_str).unwrap_or("snapshot");

    let mut events = Vec::new();

    if channel.starts_with("books") {
        for book in data_arr {
            let bids = book
                .get("bids")
                .and_then(Value::as_array)
                .map(|a| parse_flexible_levels(a))
                .unwrap_or_default();
            let asks = book
                .get("asks")
                .and_then(Value::as_array)
                .map(|a| parse_flexible_levels(a))
                .unwrap_or_default();

            if action == "snapshot" || *seq_id == 0 {
                *seq_id = 1;
                events.push(MarketEvent::DepthSnapshot {
                    symbol: canonical_symbol.to_string(),
                    last_update_id: *seq_id,
                    bids,
                    asks,
                });
            } else {
                *seq_id = seq_id.saturating_add(1);
                events.push(MarketEvent::DepthDelta {
                    symbol: canonical_symbol.to_string(),
                    first_update_id: *seq_id,
                    final_update_id: *seq_id,
                    bids,
                    asks,
                });
            }
        }
    } else if channel == "trades" {
        for t in data_arr {
            let Some(price) = t.get("px").and_then(Value::as_str).and_then(|s| s.parse::<f64>().ok()) else {
                continue;
            };
            let Some(quantity) = t.get("sz").and_then(Value::as_str).and_then(|s| s.parse::<f64>().ok()) else {
                continue;
            };
            if !price.is_finite() || price <= 0.0 || !quantity.is_finite() || quantity <= 0.0 {
                continue;
            }
            let side = t.get("side").and_then(Value::as_str).unwrap_or("buy");
            // OKX: side == "sell" -> Taker satış emri, tahtada bekleyen Bid emrine çarptı
            let is_buyer_maker = side.eq_ignore_ascii_case("sell");
            let timestamp_ms = t
                .get("ts")
                .and_then(Value::as_str)
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0);

            events.push(MarketEvent::Trade {
                symbol: canonical_symbol.to_string(),
                price,
                quantity,
                is_buyer_maker,
                timestamp_ms,
            });
        }
    }

    Ok(events)
}

/// **Coinbase Exchange Public WebSocket** (`snapshot`, `l2update`, `match` / `last_match`) mesajlarını ayrıştırır.
pub fn parse_coinbase_ws_message(
    text: &str,
    canonical_symbol: &str,
    seq_id: &mut u64,
) -> Result<Vec<MarketEvent>> {
    let root: Value = match serde_json::from_str(text) {
        Ok(v) => v,
        Err(_) => return Ok(Vec::new()),
    };

    let Some(msg_type) = root.get("type").and_then(Value::as_str) else {
        return Ok(Vec::new());
    };

    let mut events = Vec::new();

    match msg_type {
        "snapshot" => {
            let bids = root
                .get("bids")
                .and_then(Value::as_array)
                .map(|a| parse_flexible_levels(a))
                .unwrap_or_default();
            let asks = root
                .get("asks")
                .and_then(Value::as_array)
                .map(|a| parse_flexible_levels(a))
                .unwrap_or_default();

            *seq_id = 1;
            events.push(MarketEvent::DepthSnapshot {
                symbol: canonical_symbol.to_string(),
                last_update_id: *seq_id,
                bids,
                asks,
            });
        }
        "l2update" => {
            if *seq_id == 0 {
                return Ok(events);
            }
            let mut bids = Vec::new();
            let mut asks = Vec::new();

            if let Some(changes) = root.get("changes").and_then(Value::as_array) {
                for change in changes {
                    let Some(arr) = change.as_array() else {
                        continue;
                    };
                    let Some(side) = arr.first().and_then(Value::as_str) else {
                        continue;
                    };
                    let Some(price) = arr.get(1).and_then(Value::as_str).and_then(|s| s.parse::<f64>().ok()) else {
                        continue;
                    };
                    let Some(qty) = arr.get(2).and_then(Value::as_str).and_then(|s| s.parse::<f64>().ok()) else {
                        continue;
                    };
                    if !price.is_finite() || price <= 0.0 || !qty.is_finite() || qty < 0.0 {
                        continue;
                    }
                    if side.eq_ignore_ascii_case("buy") {
                        bids.push((price, qty));
                    } else {
                        asks.push((price, qty));
                    }
                }
            }

            if !bids.is_empty() || !asks.is_empty() {
                *seq_id = seq_id.saturating_add(1);
                events.push(MarketEvent::DepthDelta {
                    symbol: canonical_symbol.to_string(),
                    first_update_id: *seq_id,
                    final_update_id: *seq_id,
                    bids,
                    asks,
                });
            }
        }
        "match" | "last_match" => {
            let Some(price) = root.get("price").and_then(Value::as_str).and_then(|s| s.parse::<f64>().ok()) else {
                return Ok(events);
            };
            let Some(quantity) = root.get("size").and_then(Value::as_str).and_then(|s| s.parse::<f64>().ok()) else {
                return Ok(events);
            };
            if !price.is_finite() || price <= 0.0 || !quantity.is_finite() || quantity <= 0.0 {
                return Ok(events);
            }
            // Coinbase match: "side" alanı maker emrinin yönünü belirtir ("buy" -> maker alıcıdır)
            let side = root.get("side").and_then(Value::as_str).unwrap_or("buy");
            let is_buyer_maker = side.eq_ignore_ascii_case("buy");
            let timestamp_ms = root
                .get("time")
                .and_then(Value::as_str)
                .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                .map(|dt| dt.timestamp_millis().max(0) as u64)
                .unwrap_or_else(|| chrono::Utc::now().timestamp_millis().max(0) as u64);

            events.push(MarketEvent::Trade {
                symbol: canonical_symbol.to_string(),
                price,
                quantity,
                is_buyer_maker,
                timestamp_ms,
            });
        }
        _ => {}
    }

    Ok(events)
}

/// Snapshot senkronizasyonu sırasında tamponlanan delta paketlerinden yalnızca
/// `final_update_id > snapshot_last_update_id` olan geçerli güncellemeleri filtreler.
pub fn filter_buffered_deltas(
    buffered: Vec<MarketEvent>,
    snapshot_last_update_id: u64,
) -> Result<Vec<MarketEvent>> {
    let mut valid_events = Vec::with_capacity(buffered.len());
    let mut prev_final_update_id: Option<u64> = None;
    let target_next_id = snapshot_last_update_id.saturating_add(1);

    for event in buffered {
        match &event {
            MarketEvent::DepthDelta {
                first_update_id,
                final_update_id,
                ..
            } => {
                if *final_update_id <= snapshot_last_update_id {
                    continue;
                }

                match prev_final_update_id {
                    None => {
                        if *first_update_id > target_next_id || *final_update_id < target_next_id {
                            anyhow::bail!(
                                "L2 Snapshot senkronizasyon boşluğu (sequence gap): ilk delta U={}..u={} hedef ID ({}) aralığını kapsamıyor",
                                first_update_id,
                                final_update_id,
                                target_next_id
                            );
                        }
                    }
                    Some(prev_u) => {
                        let expected_u = prev_u.saturating_add(1);
                        if *first_update_id != expected_u {
                            anyhow::bail!(
                                "Tamponlanan L2 deltalar arasında sıra boşluğu (sequence gap): beklenen U={}, gelen U={}",
                                expected_u,
                                first_update_id
                            );
                        }
                    }
                }

                prev_final_update_id = Some(*final_update_id);
                valid_events.push(event);
            }
            _ => valid_events.push(event),
        }
    }

    Ok(valid_events)
}

/// Binance REST API üzerinden başlangıç L2 Emir Defteri Snapshot verisini çeker (yedek uç nokta destekli).
pub async fn fetch_depth_snapshot(client: &Client, symbol: &str) -> Result<MarketEvent> {
    let symbol_upper = symbol.to_uppercase();
    let mut last_err = None;

    for base_url in REST_ENDPOINTS {
        let url = format!("{base_url}?symbol={symbol_upper}&limit={SNAPSHOT_LIMIT}");
        match client.get(&url).timeout(Duration::from_secs(8)).send().await {
            Ok(resp) if resp.status().is_success() => {
                let snapshot: RestDepthSnapshot = resp
                    .json()
                    .await
                    .context("REST depth snapshot JSON ayrıştırılamadı")?;

                return Ok(MarketEvent::DepthSnapshot {
                    symbol: symbol_upper,
                    last_update_id: snapshot.last_update_id,
                    bids: parse_price_levels(&snapshot.bids),
                    asks: parse_price_levels(&snapshot.asks),
                });
            }
            Ok(resp) => {
                last_err = Some(anyhow::anyhow!(
                    "REST depth snapshot HTTP hatası: {} ({})",
                    resp.status(),
                    base_url
                ));
            }
            Err(err) => {
                last_err = Some(anyhow::anyhow!(
                    "REST depth snapshot bağlantı hatası ({}): {}",
                    base_url,
                    err
                ));
            }
        }
    }

    Err(last_err.unwrap_or_else(|| anyhow::anyhow!("Hiçbir REST uç noktasına ulaşılamadı")))
}

/// Coinbase Exchange açık REST API üzerinden başlangıç L2 Emir Defteri Snapshot verisini çeker.
async fn fetch_coinbase_depth_snapshot(
    client: &Client,
    product_id: &str,
    canonical_symbol: &str,
) -> Result<MarketEvent> {
    let url = format!("{COINBASE_REST_ENDPOINT}/{product_id}/book?level=2");
    let resp = client
        .get(&url)
        .timeout(Duration::from_secs(8))
        .send()
        .await
        .context("Coinbase REST snapshot bağlantı hatası")?;

    if !resp.status().is_success() {
        anyhow::bail!("Coinbase REST HTTP hatası: {}", resp.status());
    }

    let root: Value = resp
        .json()
        .await
        .context("Coinbase REST JSON ayrıştırılamadı")?;
    let bids = root
        .get("bids")
        .and_then(Value::as_array)
        .map(|a| parse_flexible_levels(a))
        .unwrap_or_default();
    let asks = root
        .get("asks")
        .and_then(Value::as_array)
        .map(|a| parse_flexible_levels(a))
        .unwrap_or_default();

    Ok(MarketEvent::DepthSnapshot {
        symbol: canonical_symbol.to_string(),
        last_update_id: 1,
        bids,
        asks,
    })
}

/// Dört borsanın (`Binance`, `Bybit`, `OKX`, `Coinbase`) resmi BBO / Ticker JSON yanıtlarını
/// saat kayması kalibreli `MarketEvent::CrossExchangeQuote` yapısına dönüştürür (Faz 17).
pub fn parse_cross_exchange_bbo_json(
    exchange: Exchange,
    canonical_symbol: &str,
    root: &Value,
) -> Option<MarketEvent> {
    let fallback_ts = chrono::Utc::now().timestamp_millis().max(0) as u64;

    match exchange {
        Exchange::Binance => {
            let bid = root
                .get("bidPrice")
                .or_else(|| root.get("b"))
                .and_then(Value::as_str)?
                .parse::<f64>()
                .ok()?;
            let ask = root
                .get("askPrice")
                .or_else(|| root.get("a"))
                .and_then(Value::as_str)?
                .parse::<f64>()
                .ok()?;
            let ts = root
                .get("time")
                .or_else(|| root.get("E"))
                .and_then(Value::as_u64)
                .unwrap_or(fallback_ts);
            if bid > 0.0 && ask >= bid {
                Some(MarketEvent::CrossExchangeQuote {
                    exchange,
                    symbol: canonical_symbol.to_string(),
                    best_bid: bid,
                    best_ask: ask,
                    exchange_ts_ms: ts,
                })
            } else {
                None
            }
        }
        Exchange::Bybit => {
            let ts = root
                .get("time")
                .or_else(|| root.get("ts"))
                .and_then(Value::as_u64)
                .unwrap_or(fallback_ts);
            let item = root
                .get("result")
                .and_then(|r| r.get("list"))
                .and_then(Value::as_array)
                .and_then(|arr| arr.first())
                .or_else(|| root.get("data"))?;
            let bid = item
                .get("bid1Price")
                .and_then(Value::as_str)?
                .parse::<f64>()
                .ok()?;
            let ask = item
                .get("ask1Price")
                .and_then(Value::as_str)?
                .parse::<f64>()
                .ok()?;
            if bid > 0.0 && ask >= bid {
                Some(MarketEvent::CrossExchangeQuote {
                    exchange,
                    symbol: canonical_symbol.to_string(),
                    best_bid: bid,
                    best_ask: ask,
                    exchange_ts_ms: ts,
                })
            } else {
                None
            }
        }
        Exchange::Okx => {
            let item = root
                .get("data")
                .and_then(Value::as_array)
                .and_then(|arr| arr.first())?;
            let bid = item
                .get("bidPx")
                .and_then(Value::as_str)?
                .parse::<f64>()
                .ok()?;
            let ask = item
                .get("askPx")
                .and_then(Value::as_str)?
                .parse::<f64>()
                .ok()?;
            let ts = item
                .get("ts")
                .and_then(Value::as_str)
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(fallback_ts);
            if bid > 0.0 && ask >= bid {
                Some(MarketEvent::CrossExchangeQuote {
                    exchange,
                    symbol: canonical_symbol.to_string(),
                    best_bid: bid,
                    best_ask: ask,
                    exchange_ts_ms: ts,
                })
            } else {
                None
            }
        }
        Exchange::Coinbase => {
            let bid = root
                .get("bid")
                .or_else(|| root.get("best_bid"))
                .and_then(Value::as_str)?
                .parse::<f64>()
                .ok()?;
            let ask = root
                .get("ask")
                .or_else(|| root.get("best_ask"))
                .and_then(Value::as_str)?
                .parse::<f64>()
                .ok()?;
            let ts = root
                .get("time")
                .and_then(Value::as_str)
                .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                .map(|dt| dt.timestamp_millis().max(0) as u64)
                .unwrap_or(fallback_ts);
            if bid > 0.0 && ask >= bid {
                Some(MarketEvent::CrossExchangeQuote {
                    exchange,
                    symbol: canonical_symbol.to_string(),
                    best_bid: bid,
                    best_ask: ask,
                    exchange_ts_ms: ts,
                })
            } else {
                None
            }
        }
    }
}

/// Tek bir borsadan hafifletilmiş En İyi Alış/Satış (BBO) fiyatını çeker.
async fn fetch_single_exchange_bbo(
    client: &Client,
    exchange: Exchange,
    canonical_symbol: &str,
) -> Option<MarketEvent> {
    let formatted = exchange.format_symbol(canonical_symbol);
    let url = match exchange {
        Exchange::Binance => {
            format!("https://api.binance.com/api/v3/ticker/bookTicker?symbol={formatted}")
        }
        Exchange::Bybit => {
            format!("https://api.bybit.com/v5/market/tickers?category=spot&symbol={formatted}")
        }
        Exchange::Okx => {
            format!("https://www.okx.com/api/v5/market/ticker?instId={formatted}")
        }
        Exchange::Coinbase => {
            format!("{COINBASE_REST_ENDPOINT}/{formatted}/ticker")
        }
    };

    let resp = client
        .get(&url)
        .timeout(Duration::from_millis(1_800))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let json: Value = resp.json().await.ok()?;
    parse_cross_exchange_bbo_json(exchange, canonical_symbol, &json)
}

/// Arka planda diğer borsaların En İyi Alış/Satış (BBO) verilerini ana L2 akışını
/// hiç bloklamadan (`try_send` ile asenkron yük izolasyonlu) besleyen yardımcı görev.
async fn run_cross_exchange_bbo_poller(
    http_client: Client,
    mut target_rx: watch::Receiver<StreamTarget>,
    event_tx: mpsc::Sender<MarketEvent>,
) {
    let mut interval = tokio::time::interval(Duration::from_millis(1_500));
    loop {
        tokio::select! {
            _ = interval.tick() => {
                let target = target_rx.borrow().clone();
                let sym = target.symbol;
                let fetches = Exchange::ALL
                    .iter()
                    .map(|&ex| fetch_single_exchange_bbo(&http_client, ex, &sym));
                for ev in futures_util::future::join_all(fetches).await.into_iter().flatten() {
                    // Asenkron yük izolasyonu: kuyruk doluysa ana L2 akışını asla bekletme
                    let _ = event_tx.try_send(ev);
                }
            }
            changed = target_rx.changed() => {
                if changed.is_err() {
                    break;
                }
            }
        }
    }
}

/// Faz 24: Binance 24s ticker dizisini (`GET /api/v3/ticker/24hr`) ayrıştırır,
/// sepet medyan hacmine göre bağıl hacim ivmesini (`RVOL`) hesaplar ve
/// **3 Altın Kriteri** (`RVOL >= 2.5x`, `|ΔP| <= %4.5` sıkışma, `Spread <= 4.0 bps`) sağlayan
/// `🔥 ERKEN BİRİKİM` paritelerini en üste sıralar; çoktan uçmuş (`|ΔP| >= %6.5`) FOMO paritelerini işaretler.
pub fn parse_binance_24hr_tickers_for_radar(
    root: &Value,
    watchlist: &[&str],
) -> Vec<PrePumpRadarCandidate> {
    let Some(arr) = root.as_array() else {
        return Vec::new();
    };

    struct RawTicker {
        symbol: String,
        last_price: f64,
        price_change_pct: f64,
        quote_volume_usd: f64,
        best_bid: f64,
        best_ask: f64,
    }

    let mut raw_items: Vec<RawTicker> = Vec::with_capacity(watchlist.len());
    for item in arr {
        let Some(sym) = item.get("symbol").and_then(Value::as_str) else {
            continue;
        };
        if !watchlist.is_empty() && !watchlist.iter().any(|w| w.eq_ignore_ascii_case(sym)) {
            continue;
        }
        let last_price = item
            .get("lastPrice")
            .and_then(Value::as_str)
            .and_then(|s| s.parse::<f64>().ok())
            .unwrap_or(0.0);
        let price_change_pct = item
            .get("priceChangePercent")
            .and_then(Value::as_str)
            .and_then(|s| s.parse::<f64>().ok())
            .unwrap_or(0.0);
        let quote_volume_usd = item
            .get("quoteVolume")
            .and_then(Value::as_str)
            .and_then(|s| s.parse::<f64>().ok())
            .unwrap_or(0.0);
        let best_bid = item
            .get("bidPrice")
            .and_then(Value::as_str)
            .and_then(|s| s.parse::<f64>().ok())
            .unwrap_or(0.0);
        let best_ask = item
            .get("askPrice")
            .and_then(Value::as_str)
            .and_then(|s| s.parse::<f64>().ok())
            .unwrap_or(0.0);

        if last_price > 0.0 && quote_volume_usd > 0.0 {
            raw_items.push(RawTicker {
                symbol: sym.to_ascii_uppercase(),
                last_price,
                price_change_pct,
                quote_volume_usd,
                best_bid,
                best_ask,
            });
        }
    }

    if raw_items.is_empty() {
        return Vec::new();
    }

    // Sepet medyan hacmini referans taban (`baseline_volume_usd`) olarak hesapla
    let mut vols: Vec<f64> = raw_items.iter().map(|r| r.quote_volume_usd).collect();
    vols.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mid_idx = vols.len() / 2;
    let baseline_volume_usd = if vols.len() % 2 == 1 {
        vols[mid_idx]
    } else {
        (vols[mid_idx - 1] + vols[mid_idx]) * 0.5
    }
    .max(1.0);

    let mut candidates: Vec<PrePumpRadarCandidate> = raw_items
        .into_iter()
        .map(|r| {
            PrePumpRadarCandidate::evaluate(
                r.symbol,
                r.last_price,
                r.price_change_pct,
                r.quote_volume_usd,
                baseline_volume_usd,
                r.best_bid,
                r.best_ask,
            )
        })
        .collect();

    // Sıralama: Önce `EarlyAccumulation` ve yüksek `ignition_score`, sonra `rvol_ratio`
    candidates.sort_by(|a, b| {
        b.ignition_score.cmp(&a.ignition_score).then_with(|| {
            b.rvol_ratio
                .partial_cmp(&a.rvol_ratio)
                .unwrap_or(std::cmp::Ordering::Equal)
        })
    });

    candidates
}

/// Faz 24: 20+ ana paritenin anlık 24s hacim ivmesi, fiyat sıkışması ve makas kalitesini tek REST çağrısıyla çeker.
async fn fetch_pre_pump_radar_snapshot(client: &Client) -> Option<Vec<PrePumpRadarCandidate>> {
    let symbols_json = serde_json::to_string(SCANNER_WATCHLIST_SYMBOLS).ok()?;
    let resp = client
        .get("https://api.binance.com/api/v3/ticker/24hr")
        .query(&[("symbols", &symbols_json)])
        .timeout(Duration::from_millis(2_500))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let json: Value = resp.json().await.ok()?;
    let list = parse_binance_24hr_tickers_for_radar(&json, SCANNER_WATCHLIST_SYMBOLS);
    if list.is_empty() {
        None
    } else {
        Some(list)
    }
}

/// Faz 24: Arka planda 20+ ana pariteyi FOMO ve makas filtresiyle tarayıp `[m]` modalını besleyen görev.
async fn run_pre_pump_scanner_poller(
    http_client: Client,
    mut target_rx: watch::Receiver<StreamTarget>,
    event_tx: mpsc::Sender<MarketEvent>,
) {
    let mut interval = tokio::time::interval(Duration::from_secs(8));
    loop {
        tokio::select! {
            _ = interval.tick() => {
                if let Some(candidates) = fetch_pre_pump_radar_snapshot(&http_client).await {
                    let _ = event_tx.try_send(MarketEvent::PrePumpRadarUpdate(candidates));
                }
            }
            changed = target_rx.changed() => {
                if changed.is_err() {
                    break;
                }
            }
        }
    }
}

/// Faz 37.2: Binance `premiumIndex` yanıtından 8 saatlik fonlama oranını ve bir sonraki ödeme zamanını ayrıştırır.
/// Binance sayıları metin olarak döndürür (`"lastFundingRate": "0.00010000"`).
pub fn parse_binance_premium_index(json: &Value) -> Option<(f64, Option<u64>)> {
    let rate = json
        .get("lastFundingRate")
        .and_then(|v| match v {
            Value::String(s) => s.trim().parse::<f64>().ok(),
            Value::Number(n) => n.as_f64(),
            _ => None,
        })
        .filter(|r| r.is_finite())?;
    let next_funding_time_ms = json
        .get("nextFundingTime")
        .and_then(|v| match v {
            Value::String(s) => s.trim().parse::<u64>().ok(),
            Value::Number(n) => n.as_u64(),
            _ => None,
        })
        .filter(|&t| t > 0);
    Some((rate, next_funding_time_ms))
}

/// Faz 37.2: Fonlama oranı sorgusu için sembolü ayraçlardan (`-`, `/`, `_`) arındırıp normalize eder.
pub fn normalize_funding_symbol(symbol: &str) -> String {
    symbol
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_uppercase()
}

/// Faz 37.2: Aktif sembolün Binance USDⓈ-M vadeli fonlama oranını çeker (API anahtarı gerekmez).
/// Sembolü Binance FAPI'ye iletmeden önce ayraç karakterlerini (`-`, `/`, `_`) temizler.
/// Sembolün vadeli kontratı yoksa `None` döner.
async fn fetch_binance_funding_rate(client: &Client, symbol: &str) -> Option<(f64, Option<u64>)> {
    let clean_symbol = normalize_funding_symbol(symbol);
    if clean_symbol.is_empty() {
        return None;
    }
    let resp = client
        .get("https://fapi.binance.com/fapi/v1/premiumIndex")
        .query(&[("symbol", clean_symbol)])
        .timeout(Duration::from_millis(2_500))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let json: Value = resp.json().await.ok()?;
    parse_binance_premium_index(&json)
}

/// Faz 37.2: Aktif sembolün fonlama oranını 60 saniyede bir ve sembol değişiminde hemen yenileyen görev.
async fn run_funding_rate_poller(
    http_client: Client,
    mut target_rx: watch::Receiver<StreamTarget>,
    event_tx: mpsc::Sender<MarketEvent>,
) {
    let mut interval = tokio::time::interval(Duration::from_secs(60));
    loop {
        tokio::select! {
            _ = interval.tick() => {}
            changed = target_rx.changed() => {
                if changed.is_err() {
                    break;
                }
                interval.reset();
            }
        }
        let symbol = target_rx.borrow().symbol.clone();
        if let Some((funding_rate, next_funding_time_ms)) =
            fetch_binance_funding_rate(&http_client, &symbol).await
        {
            let _ = event_tx.try_send(MarketEvent::FundingRate {
                symbol,
                funding_rate,
                next_funding_time_ms,
            });
        }
    }
}

/// Çoklu Borsa (`Binance`, `Bybit`, `OKX`, `Coinbase`) WebSocket ve REST veri akışını yöneten ana asenkron görev döngüsü.
pub async fn run_market_stream(
    mut target_rx: watch::Receiver<StreamTarget>,
    event_tx: mpsc::Sender<MarketEvent>,
) {
    let http_client = Client::builder()
        .user_agent("SpoofHound/0.3.0")
        .build()
        .unwrap_or_else(|_| Client::new());

    // Çapraz borsa Lead-Lag radarı için izole arka plan BBO senkronize edicisini başlat
    let bbo_client = http_client.clone();
    let bbo_target_rx = target_rx.clone();
    let bbo_event_tx = event_tx.clone();
    let bbo_handle = tokio::spawn(async move {
        run_cross_exchange_bbo_poller(bbo_client, bbo_target_rx, bbo_event_tx).await;
    });

    // Faz 24: Çoklu parite FOMO korumalı Pre-Pump & Hacim İvmesi tarayıcısını başlat
    let scanner_client = http_client.clone();
    let scanner_target_rx = target_rx.clone();
    let scanner_event_tx = event_tx.clone();
    let scanner_handle = tokio::spawn(async move {
        run_pre_pump_scanner_poller(scanner_client, scanner_target_rx, scanner_event_tx).await;
    });

    // Faz 37.2: Vadeli fonlama oranı takipçisini başlat
    let funding_client = http_client.clone();
    let funding_target_rx = target_rx.clone();
    let funding_event_tx = event_tx.clone();
    let funding_handle = tokio::spawn(async move {
        run_funding_rate_poller(funding_client, funding_target_rx, funding_event_tx).await;
    });

    let mut endpoint_idx = 0usize;
    let mut backoff_ms = 500u64;

    loop {
        let target = target_rx.borrow_and_update().clone();
        let ex_name = target.exchange.as_str();
        let current_symbol = target.symbol.clone();

        let _ = event_tx
            .send(MarketEvent::Status(format!(
                "[{ex_name}] {current_symbol} akışına bağlanılıyor..."
            )))
            .await;

        let stream_result = match target.exchange {
            Exchange::Binance => {
                let symbol_lower = current_symbol.to_lowercase();
                let ws_base = WS_ENDPOINTS[endpoint_idx % WS_ENDPOINTS.len()];
                let ws_url = format!(
                    "{ws_base}?streams={symbol_lower}@depth@100ms/{symbol_lower}@aggTrade"
                );
                stream_binance_symbol(
                    &http_client,
                    &current_symbol,
                    &ws_url,
                    &mut target_rx,
                    &event_tx,
                )
                .await
            }
            Exchange::Bybit | Exchange::Okx | Exchange::Coinbase => {
                stream_multi_exchange_symbol(
                    &http_client,
                    target.exchange,
                    &current_symbol,
                    &mut target_rx,
                    &event_tx,
                )
                .await
            }
        };

        match stream_result {
            Ok(StreamExitReason::TargetChanged) => {
                backoff_ms = 500;
                continue;
            }
            Ok(StreamExitReason::ReceiverClosed) => {
                break;
            }
            Err(err) => {
                let _ = event_tx
                    .send(MarketEvent::Status(format!(
                        "[{ex_name}] Bağlantı koptu ({err}). {backoff_ms}ms sonra yeniden bağlanılıyor..."
                    )))
                    .await;

                endpoint_idx = endpoint_idx.wrapping_add(1);

                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_millis(backoff_ms)) => {
                        backoff_ms = (backoff_ms * 2).min(5_000);
                    }
                    changed = target_rx.changed() => {
                        if changed.is_err() {
                            break;
                        }
                        backoff_ms = 500;
                    }
                }
            }
        }
    }

    bbo_handle.abort();
    scanner_handle.abort();
    funding_handle.abort();
}

#[derive(Debug, PartialEq, Eq)]
enum StreamExitReason {
    TargetChanged,
    ReceiverClosed,
}

/// Binance için WebSocket + REST Snapshot senkronizasyonlu akış döngüsü.
async fn stream_binance_symbol(
    http_client: &Client,
    symbol: &str,
    ws_url: &str,
    target_rx: &mut watch::Receiver<StreamTarget>,
    event_tx: &mpsc::Sender<MarketEvent>,
) -> Result<StreamExitReason> {
    let (ws_stream, _) = tokio::time::timeout(Duration::from_secs(10), connect_async(ws_url))
        .await
        .context("WebSocket bağlantı zaman aşımı")?
        .context("WebSocket bağlantısı kurulamadı")?;

    let (mut ws_write, mut ws_read) = ws_stream.split();

    let http_clone = http_client.clone();
    let symbol_owned = symbol.to_string();
    let mut snapshot_fut =
        Box::pin(async move { fetch_depth_snapshot(&http_clone, &symbol_owned).await });

    let mut buffered_events: Vec<MarketEvent> = Vec::with_capacity(64);
    let mut snapshot_event: Option<MarketEvent> = None;

    while snapshot_event.is_none() {
        tokio::select! {
            snap_res = &mut snapshot_fut => {
                snapshot_event = Some(snap_res?);
            }
            ws_res = tokio::time::timeout(WS_READ_TIMEOUT, ws_read.next()) => {
                let ws_msg = ws_res.context("Snapshot beklenirken WebSocket okuma zaman aşımı")?;
                match ws_msg {
                    Some(Ok(Message::Text(text))) => {
                        if let Ok(Some(ev)) = parse_ws_message(&text) {
                            buffered_events.push(ev);
                        }
                    }
                    Some(Ok(Message::Ping(payload))) => {
                        ws_write.send(Message::Pong(payload)).await.ok();
                    }
                    Some(Ok(Message::Close(_))) | None => {
                        anyhow::bail!("Snapshot beklenirken WebSocket kapandı");
                    }
                    Some(Err(e)) => {
                        return Err(e).context("Snapshot sırasında WebSocket okuma hatası");
                    }
                    _ => {}
                }
            }
            changed = target_rx.changed() => {
                if changed.is_err() {
                    return Ok(StreamExitReason::ReceiverClosed);
                }
                let _ = ws_write.send(Message::Close(None)).await;
                return Ok(StreamExitReason::TargetChanged);
            }
        }
    }

    let snapshot = snapshot_event.expect("snapshot_event yukarıdaki döngüde dolduruldu");
    let snapshot_last_id = match &snapshot {
        MarketEvent::DepthSnapshot { last_update_id, .. } => *last_update_id,
        _ => 0,
    };

    let valid_buffered = filter_buffered_deltas(buffered_events, snapshot_last_id)?;

    if event_tx.send(snapshot).await.is_err() {
        return Ok(StreamExitReason::ReceiverClosed);
    }

    for ev in valid_buffered {
        if event_tx.send(ev).await.is_err() {
            return Ok(StreamExitReason::ReceiverClosed);
        }
    }

    let _ = event_tx
        .send(MarketEvent::Status(format!(
            "[BINANCE] {symbol} canlı L2 akışı senkronize edildi (100ms)"
        )))
        .await;

    let mut last_activity = Instant::now();
    let mut ping_interval = tokio::time::interval(Duration::from_secs(10));
    ping_interval.tick().await;

    loop {
        tokio::select! {
            changed = target_rx.changed() => {
                if changed.is_err() {
                    return Ok(StreamExitReason::ReceiverClosed);
                }
                let _ = ws_write.send(Message::Close(None)).await;
                return Ok(StreamExitReason::TargetChanged);
            }
            _ = ping_interval.tick() => {
                if last_activity.elapsed() > WS_READ_TIMEOUT {
                    anyhow::bail!("WebSocket okuma zaman aşımı ({:?})", WS_READ_TIMEOUT);
                }
                ws_write
                    .send(Message::Ping(Vec::new().into()))
                    .await
                    .context("WebSocket Ping gönderilemedi")?;
            }
            ws_msg = ws_read.next() => {
                match ws_msg {
                    Some(Ok(Message::Text(text))) => {
                        last_activity = Instant::now();
                        if let Ok(Some(event)) = parse_ws_message(&text) {
                            if event_tx.send(event).await.is_err() {
                                return Ok(StreamExitReason::ReceiverClosed);
                            }
                        }
                    }
                    Some(Ok(Message::Ping(payload))) => {
                        last_activity = Instant::now();
                        ws_write
                            .send(Message::Pong(payload))
                            .await
                            .context("WebSocket Pong gönderilemedi")?;
                    }
                    Some(Ok(Message::Pong(_))) => {
                        last_activity = Instant::now();
                    }
                    Some(Ok(Message::Close(_))) | None => {
                        anyhow::bail!("Borsa WebSocket bağlantıyı kapattı");
                    }
                    Some(Err(err)) => {
                        return Err(err).context("WebSocket akış hatası");
                    }
                    _ => {}
                }
            }
        }
    }
}

/// Bybit, OKX ve Coinbase için WebSocket abonelik ve canlı veri akışı döngüsü.
async fn stream_multi_exchange_symbol(
    http_client: &Client,
    exchange: Exchange,
    canonical_symbol: &str,
    target_rx: &mut watch::Receiver<StreamTarget>,
    event_tx: &mpsc::Sender<MarketEvent>,
) -> Result<StreamExitReason> {
    let formatted_sym = exchange.format_symbol(canonical_symbol);
    let (ws_url, subscribe_payload) = match exchange {
        Exchange::Bybit => (
            BYBIT_WS_ENDPOINT,
            serde_json::json!({
                "op": "subscribe",
                "args": [
                    format!("orderbook.50.{formatted_sym}"),
                    format!("publicTrade.{formatted_sym}")
                ]
            })
            .to_string(),
        ),
        Exchange::Okx => (
            OKX_WS_ENDPOINT,
            serde_json::json!({
                "op": "subscribe",
                "args": [
                    {"channel": "books", "instId": formatted_sym},
                    {"channel": "trades", "instId": formatted_sym}
                ]
            })
            .to_string(),
        ),
        Exchange::Coinbase => (
            COINBASE_WS_ENDPOINT,
            serde_json::json!({
                "type": "subscribe",
                "product_ids": [formatted_sym],
                "channels": ["level2_batch", "matches"]
            })
            .to_string(),
        ),
        Exchange::Binance => unreachable!(),
    };

    let (ws_stream, _) = tokio::time::timeout(Duration::from_secs(10), connect_async(ws_url))
        .await
        .context("WebSocket bağlantı zaman aşımı")?
        .context("WebSocket bağlantısı kurulamadı")?;

    let (mut ws_write, mut ws_read) = ws_stream.split();

    ws_write
        .send(Message::Text(subscribe_payload.into()))
        .await
        .context("WebSocket abonelik mesajı gönderilemedi")?;

    let mut seq_id: u64 = 0;

    // Coinbase için başlangıç L2 emir defterini açık REST API üzerinden hemen yükle
    if exchange == Exchange::Coinbase {
        if let Ok(snap) =
            fetch_coinbase_depth_snapshot(http_client, &formatted_sym, canonical_symbol).await
        {
            seq_id = 1;
            if event_tx.send(snap).await.is_err() {
                return Ok(StreamExitReason::ReceiverClosed);
            }
        }
    }

    let _ = event_tx
        .send(MarketEvent::Status(format!(
            "[{}] {} ({}) canlı akışı aktif",
            exchange.as_str(),
            canonical_symbol,
            formatted_sym
        )))
        .await;

    let mut last_activity = Instant::now();
    let mut ping_interval = tokio::time::interval(Duration::from_secs(10));
    ping_interval.tick().await;

    loop {
        tokio::select! {
            changed = target_rx.changed() => {
                if changed.is_err() {
                    return Ok(StreamExitReason::ReceiverClosed);
                }
                let _ = ws_write.send(Message::Close(None)).await;
                return Ok(StreamExitReason::TargetChanged);
            }
            _ = ping_interval.tick() => {
                if last_activity.elapsed() > WS_READ_TIMEOUT {
                    anyhow::bail!("WebSocket okuma zaman aşımı ({:?})", WS_READ_TIMEOUT);
                }
                let ping_msg = match exchange {
                    Exchange::Bybit => Message::Text(r#"{"op":"ping"}"#.into()),
                    Exchange::Okx => Message::Text("ping".into()),
                    _ => Message::Ping(Vec::new().into()),
                };
                ws_write
                    .send(ping_msg)
                    .await
                    .context("WebSocket Ping gönderilemedi")?;
            }
            ws_msg = ws_read.next() => {
                match ws_msg {
                    Some(Ok(Message::Text(text))) => {
                        last_activity = Instant::now();
                        let parsed = match exchange {
                            Exchange::Bybit => parse_bybit_ws_message(&text, canonical_symbol, &mut seq_id),
                            Exchange::Okx => parse_okx_ws_message(&text, canonical_symbol, &mut seq_id),
                            Exchange::Coinbase => parse_coinbase_ws_message(&text, canonical_symbol, &mut seq_id),
                            Exchange::Binance => Ok(Vec::new()),
                        };
                        if let Ok(events) = parsed {
                            for ev in events {
                                if event_tx.send(ev).await.is_err() {
                                    return Ok(StreamExitReason::ReceiverClosed);
                                }
                            }
                        }
                    }
                    Some(Ok(Message::Ping(payload))) => {
                        last_activity = Instant::now();
                        ws_write
                            .send(Message::Pong(payload))
                            .await
                            .context("WebSocket Pong gönderilemedi")?;
                    }
                    Some(Ok(Message::Pong(_))) => {
                        last_activity = Instant::now();
                    }
                    Some(Ok(Message::Close(_))) | None => {
                        anyhow::bail!("Borsa WebSocket bağlantıyı kapattı");
                    }
                    Some(Err(err)) => {
                        return Err(err).context("WebSocket akış hatası");
                    }
                    _ => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_normalize_funding_symbol_strips_delimiters() {
        assert_eq!(normalize_funding_symbol("BTC-USDT"), "BTCUSDT");
        assert_eq!(normalize_funding_symbol("eth/usdt"), "ETHUSDT");
        assert_eq!(normalize_funding_symbol("sol_usdc"), "SOLUSDC");
        assert_eq!(normalize_funding_symbol("BTCUSDT"), "BTCUSDT");
        assert_eq!(normalize_funding_symbol("---"), "");
    }

    #[test]
    fn test_parse_binance_premium_index_funding_rate() {
        // Binance sayıları metin olarak döndürür
        let json: Value = serde_json::from_str(
            r#"{"symbol":"BTCUSDT","markPrice":"68000.10","lastFundingRate":"0.00010000","nextFundingTime":1730736000000,"time":1730730000000}"#,
        )
        .unwrap();
        let (rate, next) = parse_binance_premium_index(&json).expect("geçerli yanıt");
        assert!((rate - 0.0001).abs() < 1e-12);
        assert_eq!(next, Some(1_730_736_000_000));

        // Negatif oran ve sayı biçimi de kabul edilir; sıfır ödeme zamanı yok sayılır
        let json: Value =
            serde_json::from_str(r#"{"lastFundingRate":-0.0005,"nextFundingTime":0}"#).unwrap();
        let (rate, next) = parse_binance_premium_index(&json).unwrap();
        assert!((rate + 0.0005).abs() < 1e-12);
        assert_eq!(next, None);

        // Vadeli kontratı olmayan sembol için hata yanıtı
        let json: Value =
            serde_json::from_str(r#"{"code":-1121,"msg":"Invalid symbol."}"#).unwrap();
        assert!(parse_binance_premium_index(&json).is_none());
    }

    #[test]
    fn test_parse_ws_depth_update_combined_stream() {
        let raw = r#"{
            "stream": "btcusdt@depth@100ms",
            "data": {
                "e": "depthUpdate",
                "E": 1700000000100,
                "s": "BTCUSDT",
                "U": 1001,
                "u": 1005,
                "b": [["68439.50", "6.20"], ["68435.00", "18.90"]],
                "a": [["68440.00", "4.10"], ["68445.00", "145.80"]]
            }
        }"#;

        let event = parse_ws_message(raw)
            .expect("JSON ayrıştırma başarılı olmalı")
            .expect("MarketEvent üretilmeli");

        match event {
            MarketEvent::DepthDelta {
                symbol,
                first_update_id,
                final_update_id,
                bids,
                asks,
            } => {
                assert_eq!(symbol, "BTCUSDT");
                assert_eq!(first_update_id, 1001);
                assert_eq!(final_update_id, 1005);
                assert_eq!(bids, vec![(68439.50, 6.20), (68435.00, 18.90)]);
                assert_eq!(asks, vec![(68440.00, 4.10), (68445.00, 145.80)]);
            }
            other => panic!("Beklenmeyen olay tipi: {:?}", other),
        }
    }

    #[test]
    fn test_parse_ws_agg_trade_combined_stream() {
        let raw = r#"{
            "stream": "btcusdt@aggTrade",
            "data": {
                "e": "aggTrade",
                "E": 1700000000200,
                "s": "BTCUSDT",
                "a": 555123,
                "p": "68439.50",
                "q": "38.40",
                "f": 100,
                "l": 105,
                "T": 1700000000199,
                "m": true,
                "M": true
            }
        }"#;

        let event = parse_ws_message(raw)
            .expect("JSON ayrıştırma başarılı olmalı")
            .expect("MarketEvent üretilmeli");

        assert_eq!(
            event,
            MarketEvent::Trade {
                symbol: "BTCUSDT".to_string(),
                price: 68439.50,
                quantity: 38.40,
                is_buyer_maker: true,
                timestamp_ms: 1700000000199,
            }
        );
    }

    #[test]
    fn test_filter_buffered_deltas_drops_stale_updates() {
        let buffered = vec![
            MarketEvent::DepthDelta {
                symbol: "BTCUSDT".to_string(),
                first_update_id: 90,
                final_update_id: 100,
                bids: vec![],
                asks: vec![],
            },
            MarketEvent::DepthDelta {
                symbol: "BTCUSDT".to_string(),
                first_update_id: 101,
                final_update_id: 105,
                bids: vec![(68400.0, 1.5)],
                asks: vec![],
            },
            MarketEvent::Trade {
                symbol: "BTCUSDT".to_string(),
                price: 68400.0,
                quantity: 0.5,
                is_buyer_maker: false,
                timestamp_ms: 123456,
            },
        ];

        let filtered = filter_buffered_deltas(buffered, 100)
            .expect("Kesintisiz delta dizisi başarılı olmalı");
        assert_eq!(filtered.len(), 2);
        match &filtered[0] {
            MarketEvent::DepthDelta {
                final_update_id, ..
            } => assert_eq!(*final_update_id, 105),
            other => panic!("Beklenmeyen olay: {:?}", other),
        }
    }

    #[test]
    fn test_filter_buffered_deltas_detects_sequence_gap() {
        let buffered = vec![MarketEvent::DepthDelta {
            symbol: "BTCUSDT".to_string(),
            first_update_id: 105,
            final_update_id: 110,
            bids: vec![(68400.0, 2.0)],
            asks: vec![],
        }];

        let result = filter_buffered_deltas(buffered, 100);
        assert!(
            result.is_err(),
            "first_update_id > snapshot_last_update_id + 1 durumunda sequence gap hatası dönmeli"
        );
    }

    #[test]
    fn test_filter_buffered_deltas_detects_consecutive_gap() {
        let buffered = vec![
            MarketEvent::DepthDelta {
                symbol: "BTCUSDT".to_string(),
                first_update_id: 100,
                final_update_id: 105,
                bids: vec![(68400.0, 1.0)],
                asks: vec![],
            },
            MarketEvent::DepthDelta {
                symbol: "BTCUSDT".to_string(),
                first_update_id: 108,
                final_update_id: 112,
                bids: vec![(68401.0, 2.0)],
                asks: vec![],
            },
        ];

        let result = filter_buffered_deltas(buffered, 100);
        assert!(
            result.is_err(),
            "Ardışık DepthDelta paketleri arasında U != prev_u + 1 olduğunda hata dönmeli"
        );
    }

    #[test]
    fn test_parse_ws_direct_payload_single_pass() {
        let raw_direct = r#"{
            "e": "aggTrade",
            "s": "ETHUSDT",
            "p": "3450.25",
            "q": "12.50",
            "T": 1700000000999,
            "m": false
        }"#;

        let event = parse_ws_message(raw_direct)
            .expect("Doğrudan JSON ayrıştırma başarılı olmalı")
            .expect("MarketEvent üretilmeli");

        assert_eq!(
            event,
            MarketEvent::Trade {
                symbol: "ETHUSDT".to_string(),
                price: 3450.25,
                quantity: 12.50,
                is_buyer_maker: false,
                timestamp_ms: 1700000000999,
            }
        );

        let ack_msg = r#"{"result":null,"id":1}"#;
        assert_eq!(parse_ws_message(ack_msg).unwrap(), None);
    }

    #[test]
    fn test_parse_bybit_snapshot_delta_and_trade() {
        let mut seq_id = 0;

        let snap_raw = r#"{
            "topic": "orderbook.50.BTCUSDT",
            "type": "snapshot",
            "ts": 1700000000000,
            "data": {
                "s": "BTCUSDT",
                "b": [["68439.50", "6.20"]],
                "a": [["68440.00", "4.10"]]
            }
        }"#;
        let evs = parse_bybit_ws_message(snap_raw, "BTCUSDT", &mut seq_id).unwrap();
        assert_eq!(evs.len(), 1);
        assert_eq!(seq_id, 1);

        let delta_raw = r#"{
            "topic": "orderbook.50.BTCUSDT",
            "type": "delta",
            "ts": 1700000000100,
            "data": {
                "s": "BTCUSDT",
                "b": [],
                "a": [["68445.00", "145.80"]]
            }
        }"#;
        let evs = parse_bybit_ws_message(delta_raw, "BTCUSDT", &mut seq_id).unwrap();
        assert_eq!(evs.len(), 1);
        assert_eq!(seq_id, 2);

        let trade_raw = r#"{
            "topic": "publicTrade.BTCUSDT",
            "type": "snapshot",
            "data": [{
                "T": 1700000000200,
                "s": "BTCUSDT",
                "S": "Sell",
                "v": "15.5",
                "p": "68439.50"
            }]
        }"#;
        let evs = parse_bybit_ws_message(trade_raw, "BTCUSDT", &mut seq_id).unwrap();
        assert_eq!(
            evs[0],
            MarketEvent::Trade {
                symbol: "BTCUSDT".to_string(),
                price: 68439.50,
                quantity: 15.5,
                is_buyer_maker: true,
                timestamp_ms: 1700000000200,
            }
        );
    }

    #[test]
    fn test_parse_okx_and_coinbase_messages() {
        let mut okx_seq = 0;
        let okx_snap = r#"{
            "arg": {"channel": "books", "instId": "BTC-USDT"},
            "action": "snapshot",
            "data": [{
                "bids": [["68439.50", "6.20", "0", "2"]],
                "asks": [["68440.00", "4.10", "0", "1"]]
            }]
        }"#;
        let evs = parse_okx_ws_message(okx_snap, "BTCUSDT", &mut okx_seq).unwrap();
        assert_eq!(evs.len(), 1);
        assert_eq!(okx_seq, 1);

        let mut cb_seq = 1;
        let cb_delta = r#"{
            "type": "l2update",
            "product_id": "BTC-USD",
            "changes": [["buy", "68439.50", "12.00"], ["sell", "68445.00", "0.00"]]
        }"#;
        let evs = parse_coinbase_ws_message(cb_delta, "BTCUSDT", &mut cb_seq).unwrap();
        assert_eq!(evs.len(), 1);
        assert_eq!(cb_seq, 2);

        // Coinbase match RFC3339 zaman damgası ayrıştırma doğrulaması
        let cb_match = r#"{
            "type": "match",
            "product_id": "BTC-USD",
            "price": "68440.00",
            "size": "2.50",
            "side": "buy",
            "time": "2024-10-31T21:00:00.500Z"
        }"#;
        let match_evs = parse_coinbase_ws_message(cb_match, "BTCUSDT", &mut cb_seq).unwrap();
        assert_eq!(
            match_evs[0],
            MarketEvent::Trade {
                symbol: "BTCUSDT".to_string(),
                price: 68440.00,
                quantity: 2.50,
                is_buyer_maker: true,
                timestamp_ms: 1_730_408_400_500,
            }
        );

        // OKX trades kanalı ayrıştırma doğrulaması
        let okx_trade = r#"{
            "arg": {"channel": "trades", "instId": "BTC-USDT"},
            "data": [{
                "instId": "BTC-USDT",
                "px": "68439.50",
                "sz": "4.20",
                "side": "sell",
                "ts": "1700000000555"
            }]
        }"#;
        let okx_trade_evs = parse_okx_ws_message(okx_trade, "BTCUSDT", &mut okx_seq).unwrap();
        assert_eq!(
            okx_trade_evs[0],
            MarketEvent::Trade {
                symbol: "BTCUSDT".to_string(),
                price: 68439.50,
                quantity: 4.20,
                is_buyer_maker: true,
                timestamp_ms: 1_700_000_000_555,
            }
        );
    }

    #[test]
    fn test_latency_tracker_calculations_and_p99() {
        let mut tracker = LatencyTracker::new();
        assert_eq!(tracker.avg_latency_ms(), 0);
        assert_eq!(tracker.p99_latency_ms(), 0);
        assert_eq!(tracker.health_pct(), 100);
        assert!(tracker.formatted_header_badge().contains("Sağlık: %100"));

        // 1'den 100'e kadar örnekler ekle (1ms, 2ms, ..., 100ms)
        for lat in 1..=100 {
            tracker.record_sample(lat);
        }

        // Avg = (1+..+100)/100 = 5050 / 100 = 50 ms
        assert_eq!(tracker.avg_latency_ms(), 50);
        // P99 of 100 samples = 99
        assert_eq!(tracker.p99_latency_ms(), 99);
        assert_eq!(tracker.min_latency_ms(), 1);
        assert_eq!(tracker.max_latency_ms(), 100);

        // Kuyruk sağlığı simülasyonu: 2048 kapasiteli kuyrukta 100 bekleyen eleman -> ~%4 doluluk -> %96 sağlık
        tracker.record_buffer_health(100, 2048);
        assert_eq!(tracker.health_pct(), 96);
        let badge = tracker.formatted_header_badge();
        assert!(badge.contains("50ms (P99: 99ms) │ Sağlık: %96"));

        // Zaman farkı kaydı
        tracker.record_exchange_event(1_000_000, 1_000_025); // 25ms
        assert_eq!(tracker.last_latency_ms, 25);
    }

    #[test]
    fn test_parse_cross_exchange_bbo_json_all_exchanges() {
        let binance_json: Value = serde_json::from_str(
            r#"{"symbol":"BTCUSDT","bidPrice":"68000.50","bidQty":"1.2","askPrice":"68001.00","askQty":"0.8","time":1700000001000}"#,
        )
        .unwrap();
        let ev_bin =
            parse_cross_exchange_bbo_json(Exchange::Binance, "BTCUSDT", &binance_json).unwrap();
        assert_eq!(
            ev_bin,
            MarketEvent::CrossExchangeQuote {
                exchange: Exchange::Binance,
                symbol: "BTCUSDT".to_string(),
                best_bid: 68000.50,
                best_ask: 68001.00,
                exchange_ts_ms: 1_700_000_001_000,
            }
        );

        let bybit_json: Value = serde_json::from_str(
            r#"{"retCode":0,"result":{"category":"spot","list":[{"symbol":"BTCUSDT","bid1Price":"68014.20","ask1Price":"68015.20"}]},"time":1700000001040}"#,
        )
        .unwrap();
        let ev_byb =
            parse_cross_exchange_bbo_json(Exchange::Bybit, "BTCUSDT", &bybit_json).unwrap();
        assert_eq!(
            ev_byb,
            MarketEvent::CrossExchangeQuote {
                exchange: Exchange::Bybit,
                symbol: "BTCUSDT".to_string(),
                best_bid: 68014.20,
                best_ask: 68015.20,
                exchange_ts_ms: 1_700_000_001_040,
            }
        );

        let okx_json: Value = serde_json::from_str(
            r#"{"code":"0","data":[{"instId":"BTC-USDT","bidPx":"68005.00","askPx":"68006.00","ts":"1700000001020"}]}"#,
        )
        .unwrap();
        let ev_okx = parse_cross_exchange_bbo_json(Exchange::Okx, "BTCUSDT", &okx_json).unwrap();
        assert_eq!(
            ev_okx,
            MarketEvent::CrossExchangeQuote {
                exchange: Exchange::Okx,
                symbol: "BTCUSDT".to_string(),
                best_bid: 68005.00,
                best_ask: 68006.00,
                exchange_ts_ms: 1_700_000_001_020,
            }
        );

        let cb_json: Value = serde_json::from_str(
            r#"{"bid":"68000.00","ask":"68001.00","time":"2023-11-14T22:13:20.000Z"}"#,
        )
        .unwrap();
        let ev_cb =
            parse_cross_exchange_bbo_json(Exchange::Coinbase, "BTCUSDT", &cb_json).unwrap();
        assert_eq!(
            ev_cb,
            MarketEvent::CrossExchangeQuote {
                exchange: Exchange::Coinbase,
                symbol: "BTCUSDT".to_string(),
                best_bid: 68000.00,
                best_ask: 68001.00,
                exchange_ts_ms: 1_700_000_000_000,
            }
        );
    }

    #[test]
    fn test_pre_pump_radar_golden_criteria_and_fomo_filter() {
        let json: Value = serde_json::from_str(
            r#"[
                {"symbol":"SUIUSDT","lastPrice":"2.0000","priceChangePercent":"1.80","quoteVolume":"320000000.0","bidPrice":"1.9998","askPrice":"2.0002"},
                {"symbol":"PEPEUSDT","lastPrice":"0.00001200","priceChangePercent":"12.40","quoteVolume":"450000000.0","bidPrice":"0.00001199","askPrice":"0.00001201"},
                {"symbol":"ARBUSDT","lastPrice":"1.0000","priceChangePercent":"0.90","quoteVolume":"100000000.0","bidPrice":"0.9990","askPrice":"1.0010"},
                {"symbol":"OPUSDT","lastPrice":"1.8000","priceChangePercent":"1.10","quoteVolume":"90000000.0","bidPrice":"1.7998","askPrice":"1.8002"},
                {"symbol":"APTUSDT","lastPrice":"9.0000","priceChangePercent":"0.50","quoteVolume":"100000000.0","bidPrice":"8.9990","askPrice":"9.0010"}
            ]"#,
        )
        .unwrap();

        let list = parse_binance_24hr_tickers_for_radar(
            &json,
            &["SUIUSDT", "PEPEUSDT", "ARBUSDT", "OPUSDT", "APTUSDT"],
        );
        assert_eq!(list.len(), 5);

        // 1. SUIUSDT: RVOL = 3.2x (>= 2.5x), |ΔP| = %1.80 (<= %4.5 sıkışma), Spread = 2.0 bps (<= 4.0 bps)
        // -> 3 Altın Kriteri sağladığı için `EarlyAccumulation` ile 1. sırada yer almalı!
        assert_eq!(list[0].symbol, "SUIUSDT");
        assert_eq!(list[0].status, PrePumpRadarStatus::EarlyAccumulation);
        assert!(list[0].ignition_score >= 80);
        assert!(list[0]
            .status
            .label_tr()
            .contains("ERKEN BİRİKİM (Girilebilir)"));

        // 2. PEPEUSDT: Hacmi en yüksek olmasına rağmen fiyatı +%12.40 (>= %6.5) uçtuğu için
        // FOMO filtresine takılmalı (`OverextendedFomo`) ve en üste çıkarılmamalı!
        let pepe = list.iter().find(|c| c.symbol == "PEPEUSDT").unwrap();
        assert_eq!(pepe.status, PrePumpRadarStatus::OverextendedFomo);
        assert!(pepe
            .status
            .label_tr()
            .contains("AŞIRI UZAMIŞ (FOMO Riski - Uzak Dur)"));

        // 3. ARBUSDT: Spread = 20.0 bps (> 4.0 bps) olduğu için `WideSpreadIlliquid` olarak elenmeli!
        let arb = list.iter().find(|c| c.symbol == "ARBUSDT").unwrap();
        assert_eq!(arb.status, PrePumpRadarStatus::WideSpreadIlliquid);
    }
}
