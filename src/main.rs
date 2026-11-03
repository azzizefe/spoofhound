pub mod config;
pub mod detector;
pub mod network;
pub mod orderbook;
pub mod recorder;
pub mod tjr;
pub mod ui;

use std::{io, time::Duration};

use anyhow::Result;
use crossterm::{
    event::{self, Event},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{backend::CrosstermBackend, Terminal};
use tokio::sync::{mpsc, watch};

use crate::{
    config::{AppConfig, StreamTarget},
    detector::AnomalyDetector,
    network::MarketEvent,
    recorder::DEFAULT_JSONL_LOG_PATH,
    ui::{current_epoch_ms, render_ui, AppState},
};

/// Her TUI karesinde (frame) işlenecek maksimum ağ olayı sayısı (arayüz donmasını önler).
const MAX_EVENTS_PER_TICK: usize = 512;

/// TUI ekran yenileme ve klavye yoklama periyodu (~30 FPS).
const UI_TICK_RATE: Duration = Duration::from_millis(33);

/// Terminal raw modunu ve alternatif ekranı güvenli bir şekilde geri yükler.
fn restore_terminal() {
    let _ = disable_raw_mode();
    let _ = execute!(io::stdout(), LeaveAlternateScreen);
}

/// Erken hata dönüşlerinde (`?`) veya normal çıkışta terminalin her zaman eski haline
/// döndürülmesini garanti eden RAII koruyucu yapısı.
struct TerminalCleanupGuard;

impl Drop for TerminalCleanupGuard {
    fn drop(&mut self) {
        restore_terminal();
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    // Olası bir panic durumunda terminal ekranının bozuk kalmaması için kanca (hook) ekle
    let default_panic = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore_terminal();
        default_panic(info);
    }));

    let config = AppConfig::default();
    let mut app = AppState::new(config);

    // Komut satırından `--replay [dosya_yolu]` verildiyse başlangıçta geçmiş anomalileri yükle
    let args: Vec<String> = std::env::args().collect();
    if let Some(pos) = args.iter().position(|a| a == "--replay") {
        let replay_path = args
            .get(pos + 1)
            .map(String::as_str)
            .unwrap_or(DEFAULT_JSONL_LOG_PATH);
        app.load_replay_file(replay_path);
    }

    // Borsa (`[e]`), parite değişimi (`[s]/[p]/[/]`) ve yeniden senkronizasyon için watch kanalı
    let (target_tx, target_rx) = watch::channel(app.config.stream_target());

    // Borsa WebSocket + REST akışından gelen olaylar için mpsc kanalı
    let (event_tx, mut event_rx) = mpsc::channel::<MarketEvent>(2_048);

    // Arka planda kesintisiz çoklu borsa veri akışı görevini başlat
    let stream_handle = tokio::spawn(async move {
        network::run_market_stream(target_rx, event_tx).await;
    });

    // Terminal arayüzünü (Ratatui + Crossterm) başlat
    enable_raw_mode()?;
    let _cleanup_guard = TerminalCleanupGuard;

    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;
    terminal.clear()?;

    let loop_result = run_app_loop(&mut terminal, &mut app, &mut event_rx, &target_tx);

    // Çıkışta arka plan görevini sonlandır ve imleci göster (`_cleanup_guard` terminali geri yükler)
    stream_handle.abort();
    let _ = terminal.show_cursor();

    loop_result
}

/// Ana TUI çizim, ağ verisi işleme ve klavye kontrol döngüsü.
fn run_app_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    app: &mut AppState,
    event_rx: &mut mpsc::Receiver<MarketEvent>,
    target_tx: &watch::Sender<StreamTarget>,
) -> Result<()> {
    loop {
        // 1. Kuyrukta bekleyen borsa olaylarını (`DepthSnapshot`, `DepthDelta`, `Trade`) işle
        let now_ms = current_epoch_ms();
        let timestamp_label = AnomalyDetector::format_now_timestamp();
        let mut events_in_tick: usize = 0;
        for _ in 0..MAX_EVENTS_PER_TICK {
            match event_rx.try_recv() {
                Ok(market_event) => {
                    events_in_tick += 1;
                    app.handle_market_event(market_event, now_ms, &timestamp_label);
                }
                Err(_) => break,
            }
        }
        app.telemetry.record_buffer_health(events_in_tick, MAX_EVENTS_PER_TICK);

        // Sıra boşluğu (sequence gap) tespit edildiyse akışı yeniden senkronize et
        if app.resync_requested {
            app.resync_requested = false;
            let _ = target_tx.send(app.config.stream_target());
        }

        // 2. Güncel emir defteri ve IDS radar durumunu terminale çiz
        terminal.draw(|frame| render_ui(frame, app))?;

        // 3. Klavye girdilerini (`[q]`, `[e]`, `[s]`, `[p]`, `[/]`, `[f]`, `[w]`, `[r]`, `[c]`) yokla
        if event::poll(UI_TICK_RATE)? {
            if let Event::Key(key) = event::read()? {
                if app.handle_key_event(key).is_some() {
                    let _ = target_tx.send(app.config.stream_target());
                }
            }
        }

        if app.should_quit {
            break;
        }
    }

    Ok(())
}
