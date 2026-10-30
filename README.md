<div align="center">

# 🐕‍🦺 SpoofHound

**Real-Time L2 Orderbook Anomaly, Whale Spoofing & Market Manipulation Detector TUI**

[![Rust](https://img.shields.io/badge/Rust-1.80%2B-orange.svg?logo=rust)](https://www.rust-lang.org/)
[![TUI](https://img.shields.io/badge/TUI-Ratatui-blue.svg)](https://ratatui.rs/)
[![License: MIT](https://img.shields.io/badge/License-MIT-green.svg)](https://opensource.org/licenses/MIT)
[![PRs Welcome](https://img.shields.io/badge/PRs-welcome-brightgreen.svg)](http://makeapullrequest.com)

*Treat the crypto orderbook like a network packet stream. Catch the whales before they pull the rug.*

</div>

---

## ⚡ What is SpoofHound?

Retail traders look at candlestick charts; market makers and whales manipulate the **Level 2 (L2) Orderbook**. 

**SpoofHound** is an ultra-low-latency terminal application written in Rust that acts like an **Intrusion Detection System (IDS) for financial markets**. Instead of relying on lagging indicators like RSI or MACD, it connects directly to exchange WebSocket streams (`100ms` delta updates) to detect high-frequency manipulation tactics in real time—requiring **zero API keys**.

### 🎯 Key Anomalies Detected
* **👻 Whale Spoofing (Fake Walls):** Detects massive limit orders placed to scare retail traders into buying/selling, which are maliciously canceled milliseconds before price execution.
* **🧊 Iceberg Orders:** Identifies hidden institutional accumulation/distribution where trade execution volume at a specific price level significantly exceeds the visible orderbook depth.
* **⚖️ Orderbook Imbalance (OBI) Shifts:** Real-time calculation of buy/sell pressure ratios across the top $N$ ticks to spot micro-trend reversals.

---

## 🖥️ Terminal UI Layout (Preview)

```text
┌─ SpoofHound v0.1.0 ── [ Symbol: BTCUSDT ] ── [ Stream: 100ms ] ── [ OBI: -0.64 (BEARISH) ] ─┐
│                                              │                                              │
│  📊 LIVE L2 ORDERBOOK (Top Bids/Asks)        │  🚨 MANIPULATION & ANOMALY RADAR (IDS Log)   │
│  ──────────────────────────────────────────  │  ──────────────────────────────────────────  │
│  ASK  68,450.00  │ ████░░░░░░   12.40 BTC    │  [01:02:11.402] 👻 SPOOF DETECTED (ASK)      │
│  ASK  68,445.00  │ ██████████  145.80 BTC ⚠️ │   └─ 142.5 BTC ($9.7M) pulled in 320ms       │
│  ASK  68,440.00  │ ██░░░░░░░░    4.10 BTC    │      Fill rate: 0.0% -> Bullish Trap!        │
│  ─────────────── SPREAD: $0.50 ────────────  │                                              │
│  BID  68,439.50  │ ███░░░░░░░    6.20 BTC    │  [01:01:45.110] 🧊 ICEBERG DETECTED (BID)    │
│  BID  68,435.00  │ █████░░░░░   18.90 BTC    │   └─ Visible: 2.1 BTC | Executed: 38.4 BTC   │
│  BID  68,430.00  │ ██░░░░░░░░    3.50 BTC    │      Hidden buyer absorbing sell pressure.   │
│                                              │                                              │
├─ [q] Quit ── [s] Switch Pair ── [f] Filter Threshold ($500k) ── [c] Clear Logs ─────────────┤
└─────────────────────────────────────────────────────────────────────────────────────────────┘
