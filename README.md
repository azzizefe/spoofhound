<div align="center">

# 🐕‍🦺 SpoofHound

**Gerçek Zamanlı L2 Emir Defteri Anomalisi, Balina Spoofing ve Piyasa Manipülasyonu Tespit TUI'si**

[![Rust](https://img.shields.io/badge/Rust-1.80%2B-orange.svg?logo=rust)](https://www.rust-lang.org/)
[![TUI](https://img.shields.io/badge/TUI-Ratatui-blue.svg)](https://ratatui.rs/)
[![Stream](https://img.shields.io/badge/Binance_L2-100ms_Live-yellow.svg)](https://binance-docs.github.io/apidocs/spot/en/)
[![License: MIT](https://img.shields.io/badge/License-MIT-green.svg)](https://opensource.org/licenses/MIT)
[![PRs Welcome](https://img.shields.io/badge/PRs-welcome-brightgreen.svg)](http://makeapullrequest.com)

*Kripto emir defterini bir ağ paket akışı gibi ele alın. Balinaları halıyı altınızdan çekmeden (rug pull) önce yakalayın.*

</div>

---

## ⚡ SpoofHound Nedir?

Bireysel yatırımcılar mum grafiklerine bakar; piyasa yapıcılar ve balinalar ise **Seviye 2 (L2) Emir Defterini** manipüle eder.

**SpoofHound**, finansal piyasalar için bir **Saldırı Tespit Sistemi (IDS)** gibi çalışan, Rust ile yazılmış ultra düşük gecikmeli bir terminal uygulamasıdır. RSI veya MACD gibi gecikmeli göstergelere güvenmek yerine, yüksek frekanslı manipülasyon taktiklerini gerçek zamanlı olarak tespit etmek için doğrudan borsa WebSocket akışlarına (`100ms` delta güncellemeleri + `aggTrade` anlık işlemler) bağlanır ve **sıfır API anahtarı** gerektirir.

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
```

---

## 🌐 %100 Canlı Borsa Verisi (Sıfır API Anahtarı)

**Canlı veriyi doğrudan Binance Spot Piyasası'nın halka açık (API anahtarı veya üyelik gerektirmeyen) resmi sunucularından çekiyor.** Uygulama çalışma zamanında herhangi bir sahte (mock) veri kullanmaz:

### 1. Canlı WebSocket Akışı (100ms Emir Değişimleri + Anlık İşlemler)
`src/network.rs` üzerinden doğrudan şu birleşik akış uç noktalarına bağlanır:
- **Birincil Sunucu:** `wss://stream.binance.com:9443/stream?streams=btcusdt@depth@100ms/btcusdt@aggTrade`
- **Yedek Sunucu (Otomatik Failover):** `wss://data-stream.binance.vision/stream?streams=btcusdt@depth@100ms/btcusdt@aggTrade`

Bu tek bağlantı üzerinden aynı anda 2 farklı canlı veri paketi akar:
1. **`<symbol>@depth@100ms`:** Her **100 milisaniyede bir** tahtaya yeni konulan, güncellenen veya silinen (`0.0` miktarlı) alış/satış emirlerini (L2 Delta) `lastUpdateId` sıra numarası doğrulamasıyla yerel `BTreeMap` defterine işler.
2. **`<symbol>@aggTrade`:** O salisede gerçekleşen gerçek alım/satım işlemlerini getirir. Böylece büyük bir duvarın **gerçekten satılıp satılmadığını** yoksa **balina tarafından sahte olarak iptal mi edildiğini** (veya **Iceberg** gizli emri olup olmadığını) kesin olarak ayırt eder.

### 2. Başlangıç Tam Emir Defteri Fotoğrafı (REST API Snapshot)
WebSocket yalnızca *değişen* kademeleri gönderdiği için, uygulama ilk açıldığında veya `[s]` tuşuyla parite değiştirildiğinde önce tahtanın tam fotoğrafını (1.000 alış ve satış kademesi) şu resmi adreslerden çeker:
- **Birincil REST Adresi:** `https://api.binance.com/api/v3/depth?symbol=BTCUSDT&limit=1000`
- **Yedek REST Adresi:** `https://data-api.binance.vision/api/v3/depth?symbol=BTCUSDT&limit=1000`

Kısacası ekranda gördüğünüz tüm fiyatlar, BTC miktarları ve emir hareketleri doğrudan **Binance'in küresel emir defteri motorundan (`binance.com` / `binance.vision`)** gerçek zamanlı olarak bilgisayarınıza akar.

---

## 🧠 Tespit Algoritmaları ve Matematiksel Model

### 1. 👻 Balina Spoofing (Sahte Duvar) Tespiti
Bir fiyat kademesindeki toplam emir büyüklüğü ($\text{Fiyat} \times \text{Miktar}$) seçili dolar eşiğini (varsayılan `$500k`) aştığında `TrackedWall` olarak izlemeye alınır:
- Duvar tahtada dururken aynı fiyattan geçen gerçek işlemler (`aggTrade`) duvarın **Doluluk Oranını (`Fill Rate %`)** artırır:
  $$\text{Doluluk Oranı (\%)} = \frac{V_{\text{gerçekleşen}}}{V_{\text{tepe}}} \times 100$$
- Eğer duvarın en az `%70`'i kısa süre içinde ($\le 5000\text{ ms}$) tahtadan silinirse ve gerçekleşen işlem doluluk oranı **$\le \%5.0$** ise, bu emir gerçek bir alım/satım niyeti taşımayan **Spoof (Sahte Duvar)** olarak raporlanır:
  - **ASK Spoof (Sahte Satış Duvarı):** Fiyatı baskılamak için konulup çekilmiştir $\rightarrow$ **Yükseliş Tuzağı / Baskı Kalktı!**
  - **BID Spoof (Sahte Alış Duvarı):** Sahte destek algısı yaratmak için konulup çekilmiştir $\rightarrow$ **Düşüş Tuzağı!**

### 2. 🧊 Buzdağı (Iceberg) Gizli Emir Tespiti
Kurumsal algoritmalar devasa emirlerini tek seferde göstermek yerine küçük parçalar halinde otomatik yeniler. SpoofHound her kademedeki **Görünür Miktar (`visible_qty`)** ile 30 saniyelik penceredeki **Kümülatif Gerçekleşen Hacmi (`executed_qty`)** karşılaştırır:
$$V_{\text{gerçekleşen}} \ge 3.0 \times V_{\text{görünür}} \quad \text{ve} \quad (V_{\text{gerçekleşen}} \times \text{Fiyat}) \ge \text{Eşik}_{\text{USD}}$$
koşulu sağlandığında ve kademe tükenmediğinde **`🧊 ICEBERG TESPİT EDİLDİ`** alarmı üretilir.

### 3. ⚖️ Emir Defteri Dengesizliği (OBI) ve Ani Kayma
İlk $N$ (varsayılan `10`) fiyat kademesindeki alış ve satış hacimlerinden gerçek zamanlı baskı skoru hesaplanır:
$$\text{OBI} = \frac{\sum_{i=1}^{N} V_{\text{bid}, i} - \sum_{i=1}^{N} V_{\text{ask}, i}}{\sum_{i=1}^{N} V_{\text{bid}, i} + \sum_{i=1}^{N} V_{\text{ask}, i}} \in [-1.0, +1.0]$$
- $\text{OBI} \ge +0.20 \implies$ **`YÜKSELİŞ`** (Alıcı baskısı)
- $\text{OBI} \le -0.20 \implies$ **`DÜŞÜŞ`** (Satıcı baskısı)
- $-0.20 < \text{OBI} < +0.20 \implies$ **`NÖTR`**
- 5 saniyelik pencere içinde $|\Delta \text{OBI}| \ge 0.70$ büyüklüğünde sert bir dönüş yaşanırsa **`⚖️ ANİ OBI KAYMASI TESPİT EDİLDİ`** sinyali üretilir.

---

## ⌨️ Klavye Kısayolları

| Tuş | İşlev | Açıklama |
| :---: | :--- | :--- |
| **`[q]`** / **`Esc`** / **`Ctrl+C`** | **Çıkış** | Uygulamayı güvenli şekilde kapatır ve terminali eski haline döndürür. |
| **`[Space]`** | **Dondur / Devam Et** | Canlı piyasa akışını dondurur (`⏸️ AKIŞ DONDURULDU`) veya yeniden senkronize ederek devam ettirir. |
| **`[?]`** / **`[h]`** | **Kuant Rehberi** | Tüm kısayolların ve mikroyapı göstergelerinin (`OBI`, `CVD`, `Sweep`, `Spoof`, `Iceberg`) dahili Türkçe yardım penceresini açar. |
| **`[e]`** | **Borsa Değiştir** | Canlı veri akışını 4 büyük borsa arasında değiştirir: **`BINANCE`** $\rightarrow$ **`BYBIT`** $\rightarrow$ **`OKX`** $\rightarrow$ **`COINBASE`**. |
| **`[s]`** / **`[p]`** | **Çift Değiştir** | 32+ popüler parite (`BTC`, `ETH`, `SOL`, `BNB`, `XRP`, `DOGE`, `PEPE`, `SUI`, `WIF`, `ARB` vb.) arasında ileri/geri geçiş yapar. |
| **`[/]`** | **Canlı Sembol Ara** | Ekran ortasında interaktif arama kutusu açar; yazdığınız herhangi bir coini (örn. `pepe`, `sui`, `ena` $\rightarrow$ `ENAUSDT`) filtreleyip `Enter` ile bağlanır. |
| **`[a]`** | **Eşik Kalibrasyon Modu** | `[OTO]` Dinamik Dolar/derinlik adaptif kuant kalibrasyonu ile `[MANUEL]` mod arasında geçiş yapar. |
| **`[f]`** | **Filtre Eşiği** | Balina ve Spoof tespit eşiğini `$100k` $\rightarrow$ `$250k` $\rightarrow$ `$500k` $\rightarrow$ `$1M` $\rightarrow$ `$5M` arasında değiştirir. |
| **`[d]`** | **CVD Sıfırla** | Kümülatif Hacim Deltası (CVD) oturum sayacını sıfırlar. |
| **`[l]`** | **Gecikme & Telemetri** | Uçtan uca mikrosaniyelik/milisaniyelik gecikme (Avg/P99), paket hızı ve tampon sağlık monitörünü açar. |
| **`[w]`** | **Disk Kaydı (CSV/JSONL)** | Yakalanan anomalilerin `logs/anomalies.csv` ve `logs/anomalies.jsonl` dosyalarına canlı kaydını açıp kapatır. |
| **`[r]`** | **Geri Sarma (Replay)** | `logs/anomalies.jsonl` dosyasındaki geçmiş anomali kayıtlarını ve istatistikleri IDS radarına geri yükler. |
| **`[c]`** | **Kayıtları Temizle** | Sağ paneldeki IDS anomali geçmişini, sayaçları ve CVD'yi sıfırlar. |

---

## 🚀 Kurulum ve Çalıştırma

### Gereksinimler
- **Rust 1.80+** (`cargo` ve `rustc`)
- İnternet bağlantısı (Binance, Bybit, OKX ve Coinbase açık WebSocket/REST erişimi için)

### 1. Projeyi Klonlayın ve Çalıştırın
```bash
git clone https://github.com/azzizefe/spoofhound.git
cd spoofhound

# Yüksek performanslı Release modunda canlı başlatma:
cargo run --release

# Geçmişte kaydedilen anomalileri Replay modunda yükleyerek başlatma:
cargo run --release -- --replay logs/anomalies.jsonl
```

### 2. Birim ve Simülasyon Testlerini Çalıştırın
Spoof, Iceberg, OBI kayması, çoklu borsa (Binance/Bybit/OKX/Coinbase) ayrıştırıcıları, `[/]` sembol arama kutusu, CSV/JSONL Replay motoru ve Ratatui TUI çizimini doğrulayan **29 birim ve senaryo testini** çalıştırmak için:
```bash
cargo test
```

---

## 🗂️ Proje Mimarisi

```text
spoofhound/
├── Cargo.toml          # Bağımlılıklar (tokio, tokio-tungstenite, reqwest, ratatui, crossterm, serde)
├── README.md           # Proje dokümantasyonu ve mimari rehber
├── todo.md             # 10 fazlık geliştirme yol haritası ve modül açıklamaları
└── src/
    ├── main.rs         # Tokio asenkron görev orkestrasyonu, --replay CLI desteği, RAII koruyucu ve 30 FPS TUI döngüsü
    ├── config.rs       # 4 Borsa (Binance, Bybit, OKX, Coinbase), 32+ popüler parite ve dolar eşiği yapılandırması
    ├── network.rs      # Sıfır API anahtarlı çoklu borsa WebSocket ve REST L2 Snapshot istemcisi
    ├── orderbook.rs    # BTreeMap tabanlı L2 Emir Defteri, Makas (Spread), Balina Duvarı ve OBI motoru
    ├── detector.rs     # 👻 Spoofing, 🧊 Iceberg ve ⚖️ OBI Kayması IDS tespit algoritmaları
    ├── recorder.rs     # CSV/JSONL kalıcı anomali kaydedici, canlı oturum istatistikleri ve Replay okuyucu
    └── ui.rs           # Ratatui çift panelli TUI, [/] canlı sembol arama penceresi ve klavye kontrolleri
```
