# 🏛️ SpoofHound - TJR (Smart Money Concepts) Entegrasyon Mimarisi
> **Sıfır Gecikmeli, Mevcut Hot-Path'i Bozmayan ve Matematiksel Doğrulamalı SMC/TJR Motoru**

---

## 1. Yönetici Özeti ve Vizyon

TJR (Tyler J. Riches) ve genel **ICT / Smart Money Concepts (SMC)** metodolojisi; piyasa yapıcıların (market makers), kurumsal bankaların ve balinaların perakende yatırımcıları (retail) **"Likidite Avı (Liquidity Sweep)"** ile tuzağa düşürdüğü gerçeğine dayanır.

Ancak TJR ve takipçileri bu stratejiyi **TradingView üzerinde 1m/5m mum grafiklerine gözle bakarak** uygular. Bu durum iki ölümcül soruna yol açar:
1. **Gecikme (Lag):** Mum kapandığında balina çoktan kârını almış ve tahtadan çekilmiştir.
2. **Kırılım Belirsizliği (Fake Sweep vs Real Breakout):** Bir seviye aşıldığında bunun bir likidite tuzağı mı (sweep) yoksa gerçek bir trend kırılımı mı olduğunu mum çubuğuna bakarak kesin olarak bilmek imkansızdır.

### Çözümümüz:
SpoofHound'un halihazırda mikro-saniye hızında işlediği **L2 Order Book Derinliği, CVD (Kümülatif Hacim Deltası), Market Sweeps ve Spoof Detection** algoritmalarını TJR'ın kavramlarıyla birleştirmek. Böylece dünyada ilk kez **"Matematiksel ve Gerçek Zamanlı SMC/TJR Motoru"** ortaya çıkacaktır.

---

## 2. Mimari İlke: "Sistemi Bozmadan Nasıl Eklenir?" (Zero Regression Guarantee)

SpoofHound'un mevcut çalışan mimarisi (v0.3.0) 38 testle korunan, lock-free ve sıfır bellek tahsisli (zero-allocation) bir yapıya sahiptir:
* `network.rs` -> Borsalardan gelen WebSocket ham JSON mesajlarını parse eder.
* `orderbook.rs` -> Bids/Asks derinliğini ve CVD'yi tutar.
* `detector.rs` -> Spoof, Iceberg ve Market Sweeps yakalar.
* `ui.rs` -> Ratatui ile 60 FPS TUI render eder.

### Entegrasyon Stratejisi (İzole Dinleyici Modeli):
TJR modülü, mevcut hiçbir modülün iç mantığını **değiştirmez veya engellemez**. Bunun yerine **"Observer (Gözlemci)"** prensibiyle yeni bir bağımsız modül (`src/tjr.rs`) olarak eklenir.

```mermaid
flowchart TD
    WS[WebSocket Feed] --> Network[src/network.rs]
    Network -->|MarketEvent| OB[src/orderbook.rs]
    OB -->|Snapshot + Trade + Sweep| Detector[src/detector.rs]
    
    subgraph Mevcut Sistem [Dokunulmayan Çekirdek]
        Detector -->|Spoof / Sweep / Iceberg| UI[src/ui.rs]
    end

    subgraph Yeni TJR Modülü [src/tjr.rs - İzole Eklenti]
        Detector -.->|Trade & Sweep Event| TjrEngine[TjrEngine]
        OB -.->|Price & Fortress Levels| TjrEngine
        TjrEngine -->|TjrConfluenceSignal| TjrAlerts[TJR Confluence Signal]
    end

    TjrAlerts --> UI
```

* **Performans Güvencesi:** TJR motoru yalnızca tespit edilen `MarketSweepEvent` veya kritik fiyat seviyeleri aşıldığında tetiklenir; normal `apply_delta` hot-path'ini 1 nanosaniye bile yavaşlatmaz.
* **Test Bütünlüğü:** Mevcut 38 testin tamamı bağımsız kalır; TJR için kendi birim testleri (`tjr::tests`) eklenir.

---

## 3. TJR Kavramlarının Order Flow / Microstructure Karşılıkları

TJR'ın TradingView'da gözle çizdiği tüm sübjektif kavramlar, SpoofHound içinde **deterministik mikro-yapı kurallarına** dönüştürülür:

| TJR / SMC Kavramı | TradingView Gözlemcisi (Gecikmeli) | SpoofHound Deterministik Karşılığı (Anlık) |
| :--- | :--- | :--- |
| **Liquidity Pool (EQH/EQL)** | Grafik üzerine çizilen yatay çift tepe/dip çizgisi. | Son 24s en yüksek/en düşük seviyeler + `Liquidity Fortresses` (En kalın limit emir blokları). |
| **Liquidity Sweep (Likidite Avı)** | Fiyatın tepenin üstüne iğne atıp geri kapanması. | Fiyatın seviyeyi delmesi + Agresif Alışlara rağmen **CVD Absorpsiyonu** (Fiyatın ilerleyememesi). |
| **Fake Sweep vs Real Breakout** | Yazı-tura / tahmin. | **Real Breakout:** Alış Sweeps + OBI > +0.70 + CVD yükseliyor.<br>**Fake Sweep:** Alış Sweeps + OBI derhal -0.50'ye çöküyor + Gizli Iceberg Satıcı var. |
| **FVG (Fair Value Gap)** | 3 mum arasındaki gövde boşluğu. | **Liquidity Vacuum:** Agresif piyasa emrinin tahtada 5+ kademeyi delip arkasında bıraktığı sıfır likiditeli derinlik boşluğu. |
| **MSS (Market Structure Shift)** | 1m grafikte en son swing dip seviyesinin kırılması. | Sweep sonrası ilk karşıt `MarketSweepEvent` ile en yakın destek kalesinin yıkılması. |

---

## 4. `src/tjr.rs` Modül Tasarımı ve Veri Yapıları

Yeni oluşturulacak `src/tjr.rs` dosyasında yer alacak çekirdek yapılar:

```rust
// src/tjr.rs (Öneri)

use crate::orderbook::OrderedPrice;
use crate::detector::MarketSweepEvent;
use std::time::Instant;

/// TJR Likidite Seviyesi Türü
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiquidityLevelKind {
    EqualHighs,         // Eşit Tepeler (Alıcı Stopları)
    EqualLows,          // Eşit Dipler (Satıcı Stopları)
    PreviousDayHigh,    // Dünün Zirvesi (PDH)
    PreviousDayLow,     // Dünün Dibi (PDL)
    SessionHigh,        // Seans Zirvesi (London / NY High)
    SessionLow,         // Seans Dibi (London / NY Low)
}

/// Takip edilen kritik likidite havuzu
#[derive(Debug, Clone)]
pub struct LiquidityPool {
    pub price: OrderedPrice,
    pub kind: LiquidityLevelKind,
    pub created_at: Instant,
    pub is_swept: bool,
}

/// TJR Formasyonu Tipi
#[derive(Debug, Clone, PartialEq)]
pub enum TjrSetupKind {
    BearishSweepAndShort {
        swept_level: OrderedPrice,
        absorption_vol_usd: f64,
        fvg_target: OrderedPrice,
    },
    BullishSweepAndLong {
        swept_level: OrderedPrice,
        absorption_vol_usd: f64,
        fvg_target: OrderedPrice,
    },
}

/// Üretilen Yüksek Olasılıklı TJR İşlem Sinyali
#[derive(Debug, Clone)]
pub struct TjrSignal {
    pub symbol: String,
    pub setup: TjrSetupKind,
    pub confidence_score: u8, // 0 - 100
    pub r_multiple_potential: f64, // Risk/Reward oranı (örn: 1:3.5)
    pub timestamp: Instant,
}

/// Ana TJR Değerlendirme Motoru
pub struct TjrEngine {
    pub active_pools: Vec<LiquidityPool>,
    pub recent_signals: Vec<TjrSignal>,
    pub max_history: usize,
}

impl TjrEngine {
    pub fn new() -> Self {
        Self {
            active_pools: Vec::with_capacity(32),
            recent_signals: Vec::with_capacity(64),
            max_history: 64,
        }
    }

    /// Yeni bir piyasa işlemi ve sweep gerçekleştiğinde çalışır
    pub fn on_market_sweep(&mut self, sweep: &MarketSweepEvent, current_cvd: f64, current_obi: f64) -> Option<TjrSignal> {
        // 1. Sweep bilinen bir likidite havuzunu deldi mi?
        // 2. CVD ve OBI teyit ediyor mu (Absorpsiyon var mı)?
        // 3. Varsa TjrSignal üret.
        None
    }
}
```

---

## 5. TUI Arayüzüne Entegrasyon (Terminali Kirletmeden)

Mevcut TUI arayüzünü bozmamak için kullanıcıya opsiyonel bir **TJR Smart Money HUD** sunulacaktır:

1. **Yeni Kısayol: `[m]` (Smart Money / TJR Mode):**
   - Basıldığında ekranın alt veya sağ panelinde **TJR Confluence Kutusu** açılır.
   - İkinci kez basıldığında kapanır.
2. **HUD Görünümü (ASCII Mockup):**

```text
┌─── [m] TJR SMART MONEY CONFLUENCE ──────────────────────────────────────────┐
│ SETUP    : 🚨 BEARISH LIQUIDITY SWEEP & REVERSAL                            │
│ LEVEL    : Swept Previous Day High @ $104.50 (Volume: $3.8M)                │
│ ORDERFLOW: Aggressor Buy Absorbed | OBI: -0.68 | CVD Divergence Detected   │
│ STRUCTURE: Market Structure Shift (MSS) Confirmed Below $103.90             │
│ ACTION   : SHORT ENTRY @ $104.10 | Invalidation: $104.60 | Target: $102.20 │
│ CONFLUENCE SCORE: [████████████████░░░░] 82% HIGH PROBABILITY (R:R = 1:3.8) │
└─────────────────────────────────────────────────────────────────────────────┘
```

---

## 6. Aşamalı Uygulama Planı (Step-by-Step Implementation Roadmap)

* **Adım 1: `src/tjr.rs` İskeletinin Kurulması**
  - `LiquidityPool` ve `TjrEngine` yapılarının sıfır bağımlılıkla yazılması.
  - Havuz seviyelerinin (son 24 saat tepe/dip) dinamik güncellenmesi.
* **Adım 2: Sweep & Absorption Onay Algoritması**
  - Bir seviye süpürüldüğünde CVD'nin divergence yapıp yapmadığını ve OBI'nin ters yöne dönüp dönmediğini doğrulayan mantığın yazılması.
* **Adım 3: Liquidity Vacuum (Mikro-FVG) Hesaplaması**
  - Hızlı kademe boşalmalarında geri çekilme (retest) hedef fiyatının hesaplanması.
* **Adım 4: TUI `[m]` Paneli ve Unit Testleri**
  - Ratatui arayüzüne modal/widget olarak eklenmesi.
  - En az 5 adet kapsamlı birim test (`cargo test`) ile simüle edilmiş sweep senaryolarının doğrulanması.

