pub mod config;
pub mod detector;
pub mod network;
pub mod orderbook;
pub mod ui;

use anyhow::Result;
use config::AppConfig;
use ui::AppState;

#[tokio::main]
async fn main() -> Result<()> {
    let config = AppConfig::default();
    let _app = AppState::new(config);

    println!("🐕‍🦺 SpoofHound v0.1.0 — Çekirdek mimari hazır.");
    Ok(())
}

