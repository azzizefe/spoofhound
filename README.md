<div align="center">

# 🐕‍🦺 SpoofHound

**Gerçek Zamanlı L2 Emir Defteri Anomalisi, Balina Spoofing ve Piyasa Manipülasyonu Tespit TUI'si**

[![Rust](https://img.shields.io/badge/Rust-1.80%2B-orange.svg?logo=rust)](https://www.rust-lang.org/)
[![TUI](https://img.shields.io/badge/TUI-Ratatui-blue.svg)](https://ratatui.rs/)
[![License: MIT](https://img.shields.io/badge/License-MIT-green.svg)](https://opensource.org/licenses/MIT)
[![PRs Welcome](https://img.shields.io/badge/PRs-welcome-brightgreen.svg)](http://makeapullrequest.com)

*Kripto emir defterini bir ağ paket akışı gibi ele alın. Balinaları halıyı altınızdan çekmeden (rug pull) önce yakalayın.*

</div>

---

## ⚡ SpoofHound Nedir?

Bireysel yatırımcılar mum grafiklerine bakar; piyasa yapıcılar ve balinalar ise **Seviye 2 (L2) Emir Defterini** manipüle eder.

**SpoofHound**, finansal piyasalar için bir **Saldırı Tespit Sistemi (IDS)** gibi çalışan, Rust ile yazılmış ultra düşük gecikmeli bir terminal uygulamasıdır. RSI veya MACD gibi gecikmeli göstergelere güvenmek yerine, yüksek frekanslı manipülasyon taktiklerini gerçek zamanlı olarak tespit etmek için doğrudan borsa WebSocket akışlarına (`100ms` delta güncellemeleri) bağlanır ve **sıfır API anahtarı** gerektirir.

### 🎯 Tespit Edilen Başlıca Anomaliler
- **👻 Balina Spoofing'i (Sahte Duvarlar):** Bireysel yatırımcıları korkutup alım/satım yapmaya yönlendirmek için konulan ve fiyat gerçekleşmeden milisaniyeler önce kötü niyetle iptal edilen devasa limit emirlerini tespit eder.
- **🧊 Buzdağı (Iceberg) Emirleri:** Belirli bir fiyat seviyesindeki işlem hacminin, görünür emir defteri derinliğini önemli ölçüde aştığı gizli kurumsal birikim/dağıtım hareketlerini belirler.
- **⚖️ Emir Defteri Dengesizliği (OBI) Kaymaları:** Mikro trend dönüşlerini yakalamak için ilk $N$ fiyat kademesindeki alım/satım baskısı oranlarını gerçek zamanlı olarak hesaplar.

---

## 🖥️ Terminal Arayüzü (Önizleme)

```text
┌─ SpoofHound v0.1.0 ── [ Sembol: BTCUSDT ] ── [ Akış: 100ms ] ──── [ OBI: -0.64 (DÜŞÜŞ) ] ───┐
│                                              │                                              │
│  📊 CANLI L2 EMİR DEFTERİ (En İyi Alış/Satış)│  🚨 MANİPÜLASYON & ANOMALİ RADARI (IDS Kaydı)│
│  ──────────────────────────────────────────  │  ──────────────────────────────────────────  │
│  ASK  68,450.00  │ ████░░░░░░   12.40 BTC    │  [01:02:11.402] 👻 SPOOF TESPİT EDİLDİ (ASK) │
│  ASK  68,445.00  │ ██████████  145.80 BTC ⚠️ │   └─ 142.5 BTC ($9.7M) 320ms'de çekildi      │
│  ASK  68,440.00  │ ██░░░░░░░░    4.10 BTC    │      Doluluk: 0.0% -> Yükseliş Tuzağı!       │
│  ─────────────── MAKAS: $0.50 ─────────────  │                                              │
│  BID  68,439.50  │ ███░░░░░░░    6.20 BTC    │  [01:01:45.110] 🧊 ICEBERG TESPİT EDİLDİ(BID)│
│  BID  68,435.00  │ █████░░░░░   18.90 BTC    │   └─ Görünür: 2.1 BTC | Gerçekleşen: 38.4 BTC│
│  BID  68,430.00  │ ██░░░░░░░░    3.50 BTC    │      Gizli alıcı satış baskısını emiyor.     │
│                                              │                                              │
├─ [q] Çıkış ── [s] Çift Değiştir ── [f] Filtre Eşiği ($500k) ── [c] Kayıtları Temizle ───────┤
└─────────────────────────────────────────────────────────────────────────────────────────────┘