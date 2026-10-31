use std::time::Duration;

use anyhow::{Context, Result};
use futures_util::{SinkExt, StreamExt};
use reqwest::Client;
use serde::Deserialize;
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;
use tokio_tungstenite::{connect_async, tungstenite::protocol::Message};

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

/// Başlangıç REST Snapshot derinlik limiti
const SNAPSHOT_LIMIT: u16 = 1000;

/// WebSocket okuma zaman aşımı süresi
const WS_READ_TIMEOUT: Duration = Duration::from_secs(15);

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

/// Ham WebSocket JSON metnini ayrıştırıp `MarketEvent` üretir.
///
/// Yüksek frekanslı mesajlarda çift JSON ayrıştırma maliyetini önlemek için
/// önce yükün yapısını (`"data"` zarfı vs doğrudan `"e"` olayı) kontrol eder ve
/// tek geçişte (single-pass) seriden çıkarır.
pub fn parse_ws_message(text: &str) -> Result<Option<MarketEvent>> {
    let trimmed = text.trim_start();
    if !trimmed.starts_with('{') {
        return Ok(None);
    }

    let payload = if trimmed.starts_with(r#"{"stream""#) || trimmed.contains(r#""data":"#) || trimmed.contains(r#""data": {"#) {
        match serde_json::from_str::<CombinedStreamEnvelope>(trimmed) {
            Ok(envelope) => envelope.data,
            Err(_) => return Ok(None),
        }
    } else if trimmed.contains(r#""e""#) {
        match serde_json::from_str::<WsStreamPayload>(trimmed) {
            Ok(direct) => direct,
            Err(_) => return Ok(None),
        }
    } else {
        return Ok(None);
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

/// Snapshot senkronizasyonu sırasında tamponlanan delta paketlerinden yalnızca
/// `final_update_id > snapshot_last_update_id` olan geçerli güncellemeleri filtreler.
///
/// Binance resmi L2 senkronizasyon protokolüne göre:
/// - `final_update_id <= snapshot_last_update_id` olan eski paketler atılır.
/// - Snapshot sonrası işlenen **ilk** `DepthDelta` paketi mutlaka
///   `first_update_id <= snapshot_last_update_id + 1` ve
///   `final_update_id >= snapshot_last_update_id + 1` koşulunu sağlamalıdır.
/// - Eğer `first_update_id > snapshot_last_update_id + 1` ise paket kaybı (sequence gap)
///   oluşmuştur; `Err` döndürülerek üst katmanın Snapshot'ı yeniden çekmesi sağlanır.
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

/// REST API üzerinden başlangıç L2 Emir Defteri Snapshot verisini çeker (yedek uç nokta destekli).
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

/// Borsa WebSocket ve REST veri akışını yöneten ana asenkron görev döngüsü.
///
/// - `symbol_rx`: Kullanıcı `[s]` tuşuyla parite değiştirdiğinde anında yeni sembole geçiş yapar.
/// - `event_tx`: Yakalanan `MarketEvent` paketlerini emir defteri ve IDS motoruna iletir.
pub async fn run_market_stream(
    mut symbol_rx: watch::Receiver<String>,
    event_tx: mpsc::Sender<MarketEvent>,
) {
    let http_client = Client::builder()
        .user_agent("SpoofHound/0.1.0")
        .build()
        .unwrap_or_else(|_| Client::new());

    let mut endpoint_idx = 0usize;
    let mut backoff_ms = 500u64;

    loop {
        let current_symbol = symbol_rx.borrow_and_update().clone();
        let symbol_lower = current_symbol.to_lowercase();
        let ws_base = WS_ENDPOINTS[endpoint_idx % WS_ENDPOINTS.len()];
        let ws_url = format!(
            "{ws_base}?streams={symbol_lower}@depth@100ms/{symbol_lower}@aggTrade"
        );

        let _ = event_tx
            .send(MarketEvent::Status(format!(
                "{current_symbol} akışına bağlanılıyor..."
            )))
            .await;

        let stream_result = stream_single_symbol(
            &http_client,
            &current_symbol,
            &ws_url,
            &mut symbol_rx,
            &event_tx,
        )
        .await;

        match stream_result {
            Ok(StreamExitReason::SymbolChanged) => {
                // Kullanıcı parite değiştirdi, beklemeden yeni sembole bağlan
                backoff_ms = 500;
                continue;
            }
            Ok(StreamExitReason::ReceiverClosed) => {
                // Uygulama kapatıldı
                break;
            }
            Err(err) => {
                let _ = event_tx
                    .send(MarketEvent::Status(format!(
                        "Bağlantı koptu ({err}). {backoff_ms}ms sonra yeniden bağlanılıyor..."
                    )))
                    .await;

                endpoint_idx = endpoint_idx.wrapping_add(1);

                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_millis(backoff_ms)) => {
                        backoff_ms = (backoff_ms * 2).min(5_000);
                    }
                    changed = symbol_rx.changed() => {
                        if changed.is_err() {
                            break;
                        }
                        backoff_ms = 500;
                    }
                }
            }
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum StreamExitReason {
    SymbolChanged,
    ReceiverClosed,
}

/// Tek bir sembol için WebSocket bağlantısını kurar, başlangıç REST Snapshot senkronizasyonunu
/// gerçekleştirir ve 100ms delta + aggTrade mesajlarını aktarır.
async fn stream_single_symbol(
    http_client: &Client,
    symbol: &str,
    ws_url: &str,
    symbol_rx: &mut watch::Receiver<String>,
    event_tx: &mpsc::Sender<MarketEvent>,
) -> Result<StreamExitReason> {
    let (ws_stream, _) = tokio::time::timeout(Duration::from_secs(10), connect_async(ws_url))
        .await
        .context("WebSocket bağlantı zaman aşımı")?
        .context("WebSocket bağlantısı kurulamadı")?;

    let (mut ws_write, mut ws_read) = ws_stream.split();

    // 1. Adım: REST Snapshot çekilirken gelen ilk WebSocket delta mesajlarını kaçırmamak için
    // paralel olarak REST Snapshot görevini başlatıyoruz.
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
            changed = symbol_rx.changed() => {
                if changed.is_err() {
                    return Ok(StreamExitReason::ReceiverClosed);
                }
                let _ = ws_write.send(Message::Close(None)).await;
                return Ok(StreamExitReason::SymbolChanged);
            }
        }
    }

    // 2. Adım: Snapshot'ı gönder ve tamponlanan delta paketlerini `last_update_id` ile filtrele.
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
            "{symbol} canlı L2 akışı senkronize edildi (100ms)"
        )))
        .await;

    // 3. Adım: Sürekli canlı WebSocket akışı ve Ping/Pong yönetimi
    let mut last_activity = Instant::now();
    let mut ping_interval = tokio::time::interval(Duration::from_secs(10));
    ping_interval.tick().await; // İlk anlık tick'i atla

    loop {
        tokio::select! {
            changed = symbol_rx.changed() => {
                if changed.is_err() {
                    return Ok(StreamExitReason::ReceiverClosed);
                }
                let _ = ws_write.send(Message::Close(None)).await;
                return Ok(StreamExitReason::SymbolChanged);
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

#[cfg(test)]
mod tests {
    use super::*;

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
            first_update_id: 105, // 100 + 1 = 101 olmalıydı, arada boşluk (gap) var!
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
                first_update_id: 108, // 105 + 1 = 106 olmalıydı, ardışık deltalar arasında boşluk var!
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

        // Bilinmeyen / abonelik onay mesajları tek geçişte None dönmeli
        let ack_msg = r#"{"result":null,"id":1}"#;
        assert_eq!(parse_ws_message(ack_msg).unwrap(), None);
    }
}
