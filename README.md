<div align="center">

# 🐕‍🦺 SpoofHound

**Gerçek Zamanlı L2 Emir Defteri Anomalisi, Balina Spoofing ve Piyasa Manipülasyonu Tespit TUI'si**

[![Rust](https://img.shields.io/badge/Rust-1.80%2B-orange.svg?logo=rust)](https://www.rust-lang.org/)
[![Version](https://img.shields.io/badge/Version-0.5.0-blue.svg)](https://github.com/azzizefe/spoofhound)
[![TUI](https://img.shields.io/badge/TUI-Ratatui_0.29-blue.svg)](https://ratatui.rs/)
[![Exchanges](https://img.shields.io/badge/Exchanges-Binance_Bybit_OKX_Coinbase-yellow.svg)](https://github.com/azzizefe/spoofhound)
[![Tests](https://img.shields.io/badge/Tests-63%2F63_Passing-brightgreen.svg)](https://github.com/azzizefe/spoofhound)
[![License: MIT](https://img.shields.io/badge/License-MIT-green.svg)](https://opensource.org/licenses/MIT)

*Kripto emir defterini bir ağ paket akışı gibi ele alın. Balinaları halıyı altınızdan çekmeden (rug pull) önce yakalayın.*

</div>

---

## ⚡ SpoofHound Nedir?

Bireysel yatırımcılar mum grafiklerine bakar; piyasa yapıcılar ve balinalar ise **Seviye 2 (L2) Emir Defterini** manipüle eder.

**SpoofHound**, finansal piyasalar için bir **Saldırı Tespit Sistemi (IDS)** gibi çalışan, Rust ile yazılmış ultra düşük gecikmeli bir terminal uygulamasıdır. RSI veya MACD gibi gecikmeli göstergelere güvenmek yerine, yüksek frekanslı manipülasyon taktiklerini gerçek zamanlı olarak tespit etmek için doğrudan 4 büyük küresel borsanın WebSocket akışlarına (`100ms` delta güncellemeleri + `aggTrade` / `match` anlık işlemler) bağlanır ve **sıfır API anahtarı** gerektirir.

### 🎯 Tespit Edilen Başlıca Anomaliler & Kuant Metrikleri
- **👻 Balina Spoofing'i (Sahte Duvarlar):** Bireysel yatırımcıları korkutup alım/satım yapmaya yönlendirmek için konulan ve fiyat gerçekleşmeden milisaniyeler önce kötü niyetle iptal edilen devasa limit emirlerini tespit eder.
- **🧊 Buzdağı (Iceberg) Emirleri:** Belirli bir fiyat seviyesindeki işlem hacminin, görünür emir defteri derinliğini önemli ölçüde aştığı gizli kurumsal birikim/dağıtım hareketlerini belirler.
- **⚖️ Emir Defteri Dengesizliği (OBI) Kaymaları:** Mikro trend dönüşlerini yakalamak için ilk $N$ fiyat kademesindeki alım/satım baskısı oranlarını gerçek zamanlı olarak hesaplar.
- **🌊 Kümülatif Hacim Deltası (CVD):** Gerçekleşen agresif alıcı/satıcı baskısını ve son 60 saniyelik oranını hesaplar.
- **💥 Agresif Piyasa Baskını (Whale Market Sweep):** $\le 1500\text{ ms}$ gibi kısa bir zaman diliminde birden fazla fiyat kademesini süpüren büyük hacimli agresif market emirlerini yakalar.
- **🏰 Likidite Kaleleri (Destek ve Direnç):** Tahtadaki en yüksek hacimli kurumsal duvarları ve mevcut fiyata olan yüzdesel uzaklığını tek bakışta özetler.
- **⏱️ Uçtan Uca Gecikme Telemetrisi:** Ağdan ekrana mikrosaniyelik gecikmeyi (Avg, P99) ve asenkron tampon sağlığını izler.
- **🧬 İstatistiksel Balina Algoritma İmzası (Faz 16):** Cancel-to-Fill oranı, spread uzaklığı ve boyut varyansı ile `🤖 HFT Market Maker`, `🐋 Kurumsal TWAP/VWAP` ve `🎣 Katmanlı Avcı (Layering)` botlarını sınıflandırır.
- **⚡ Saat Kayması Kalibreli Çapraz Borsa Lead-Lag Radarı (`[x]` — Faz 17):** 4 borsanın resmi zaman damgalarını ($\Delta t_{\text{rel}}$ EMA) kalibre ederek ters nedenselliği önler ve gerçek fiyat öncüsünü (`👑`) yakalar.
- **🌪️ Spot Likidite Vakumu & Kurumsal Emilim Rejimi (Faz 18):** Sol panelde canlı `💥 Likidite Vakumu`, `🛡️ Gizli Emilim`, `🕳️ Ani Derinlik Çökmesi` ve `⚖️ Dengeli Piyasa Yapıcılığı` rejimini sınıflandırır.
- **🔔 Akıllı Soğuma Korumalı Taktik Alarm (`[b]` — Faz 19):** 15s taban üstel soğuma (`15s -> 30s -> 60s -> 120s`) ve 1.5s kenarlık görsel flaşı ile alarm yorgunluğunu önler.
- **🎯 Komisyon ve Kayma Cezalı Gölge PnL & Alfa Karnesi (`[t]` — Faz 20):** Her sinyale $\ge 5.0\text{ bps}$ Taker komisyonu ve 1-2 kademe kayma cezası uygulayarak `5s`, `30s` ve `60s` vadelerinde gerçekçi Net Win Rate ve Net Alfa (bps/USD) hesaplar.
- **🎯 Çoklu Faktör Konfluens & `A+` Sniper İşlem Planlayıcı (Faz 21):** 5 kurumsal faktör (`Spoof/Iceberg`, `OBI`, `CVD`, `Lead-Lag`, `Spot Rejimi`), $\ge 10\text{s}$ doğrulanmış kale zırhı ve karşı duvar farkındalıklı dinamik `R:R` vetosu (`Net R:R < 1.8` engeli).
- **🛡️ 60 Günde 2x Bileşik Kasa, Komisyon Kalkanı & Anti-Martingale Kelly (`[k]` — Faz 22):** `Max 3x` efektif kaldıraç tavanı, `%20` Taker komisyon erozyonu vetosu (`Maker Post-Only` zorunluluğu), ardışık stoplarda yarı-risk (`%1.6 -> %0.8`) ve `-%3.0` günlük devre kesici şalter.
- **🧲 3-Aşamalı Seans Likidite Avı (`Sweep -> Emilim -> Mikro-BOS`) & Isınmalı VWAP $\pm 2\sigma$ (Faz 23):** Düşen bıçağı tutma hatasını sıfırlayan 3 aşamalı dönüş onayı ve ısınma korumalı (`Warm-Up Gated`) Rolling VWAP mıknatıs bantları.
- **📡 FOMO Korumalı Patlama Öncesi Sıkışma & Hacim İvmesi Tarayıcı (`[m]` — Faz 24):** 24 ana paritede `RVOL >= 2.5x`, fiyat sıkışması (`|ΔP| <= %4.5`) ve dar makas (`Spread <= 4.0 bps`) filtresiyle erken birikimleri yakalar; çoktan uçmuş FOMO tuzaklarını (`|ΔP| >= %6.5`) eler.
- **🎫 Parçalı Kâr Kilitleyen (`%50 TP1 + Breakeven`) İşlem Bileti ve 60 Günlük 2x Eğrisi (`[g]` — Faz 25):** İğne korumalı `TP1` dolumunda pozisyonun `%50`'sini net kârla cebine koyar, kalan `%50`'nin stopunu `Giriş + Komisyon (Tam Risk-Free Breakeven)` seviyesine çeker ve tüm işlemleri `logs/compounding_journal.csv` günlüğüne yazar.

---

## 🖥️ Terminal Arayüzü (Önizleme — v0.3.0)

```text
┌─ SpoofHound v0.3.0 ── [ Borsa: BINANCE ] ── [ Sembol: BTCUSDT ] ── [ OBI: +0.45 (ALIŞ BASKISI) ] ── [ CVD: +$1.4M (68% Alıcı) ] ── [ ⏱️ 24ms (P99: 42ms) │ Sağlık: %100 ] ─┐
│                                                                      │                                                                      │
│  📊 CANLI L2 EMİR DEFTERİ (En İyi Alış/Satış)                        │  🚨 MANİPÜLASYON & ANOMALİ RADARI (IDS Kaydı)                        │
│  ──────────────────────────────────────────────────────────────────  │  ──────────────────────────────────────────────────────────────────  │
│  ASK  68,450.00  │ ████░░░░░░   12.40 BTC                            │  [01:02:11.402] 👻 SPOOF TESPİT EDİLDİ (ASK)                         │
│  ASK  68,445.00  │ ██████████  145.80 BTC ⚠️                         │   └─ 142.5 BTC ($9.7M) 320ms'de çekildi                              │
│  ASK  68,440.00  │ ██░░░░░░░░    4.10 BTC                            │      Doluluk: 0.0% -> Yükseliş Tuzağı!                               │
│  ─────────────── MAKAS: $0.50 (Spread %0.0007) ────────────────────  │                                                                      │
│  BID  68,439.50  │ ███░░░░░░░    6.20 BTC                            │  [01:01:45.110] 🧊 ICEBERG TESPİT EDİLDİ (BID)                       │
│  BID  68,435.00  │ █████░░░░░   18.90 BTC                            │   └─ Görünür: 2.1 BTC | Gerçekleşen: 38.4 BTC                        │
│  BID  68,430.00  │ ██░░░░░░░░    3.50 BTC                            │      Gizli alıcı satış baskısını emiyor.                             │
│  ──────────────────────────────────────────────────────────────────  │                                                                      │
│  🛡️ Destek: 68,430.00 ($2.4M | -0.15%) │ ⚔️ Direnç: 68,450.00 ($3.1M)  │  [01:00:22.050] 💥 AGRESİF ALIM BASKINI (Whale Market Sweep)         │
│                                                                      │   └─ 48.2 BTC ($3.3M) 4 kademeyi süpürdü (680ms)                     │
├─ [q] Çıkış ─ [e] Borsa ─ [s/p] Çift ─ [/] Sembol Ara ─ [a] Mod ─ [f] Eşik ─ [d] CVD Sıfırla ─ [l] Telemetri ─ [Space] Dondur ─ [?] Rehber ─ [w] Kayıt ─ [r] Replay ─ [c] Temizle ─┤
└─────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────┘
```

---

## 🌐 Çoklu Borsa Desteği (Binance + Bybit + OKX + Coinbase — Sıfır API Anahtarı)

SpoofHound, küresel kripto likiditesinin %80'inden fazlasını oluşturan 4 büyük borsaya doğrudan bağlanır. Tek tuşla (**`[e]`**) borsalar arasında geçiş yapabilirsiniz:
1. **Binance:** L2 100ms Delta (`btcusdt@depth@100ms`) + Anlık İşlemler (`btcusdt@aggTrade`)
2. **Bybit:** Spot V5 Public WebSocket (`orderbook.50.<SYM>`) + Gerçekleşen İşlemler (`publicTrade.<SYM>`)
3. **OKX:** V5 Public WebSocket (`books` / `books5`) + Anlık İşlemler (`trades`)
4. **Coinbase:** Exchange Public WebSocket (`level2_batch` / `matches`)

Tüm borsalar için başlangıçta tam L2 Snapshot çekilir ve gelen delta güncellemeleri sıra numarası (`lastUpdateId`, `seqId`) doğrulamasıyla yerel `BTreeMap` defterine işlenir.

---

## 🧠 Tespit Algoritmaları ve Matematiksel Model

### 1. 👻 Balina Spoofing (Sahte Duvar) Tespiti
Bir fiyat kademesindeki toplam emir büyüklüğü ($\text{Fiyat} \times \text{Miktar}$) seçili dolar eşiğini (örn. `$500k`) aştığında `TrackedWall` olarak izlemeye alınır:
- Duvar tahtada dururken aynı fiyattan geçen gerçek işlemler (`TradeEvent`) duvarın **Doluluk Oranını (`Fill Rate %`)** artırır:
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

### 4. 🌊 Kümülatif Hacim Deltası (CVD) ve Agresif İşlem Oranı
Gerçekleşen piyasa emirlerinin (Taker) alış ve satış farkı anlık olarak toplanır:
$$\text{CVD} = \sum V_{\text{taker\_buy}} - \sum V_{\text{taker\_sell}}$$
Son 60 saniyelik kayan penceredeki işlemler analiz edilerek üst barda dinamik alıcı/satıcı yüzdesi (örn. `%68 Alıcı`) sunulur. **`[d]`** tuşu ile oturum sıfırlanabilir.

### 5. 💥 Agresif Piyasa Baskını (Whale Market Sweep) Tespiti
Büyük kurumsal alıcı veya satıcıların tek bir kademeyle yetinmeyip $\le 1500\text{ ms}$ içinde birden fazla fiyat kademesini süpürerek piyasayı yukarı veya aşağı ittiği durumlar yakalanır ve **`💥 AGRESİF ALIM BASKINI`** / **`💥 AGRESİF SATIŞ BASKINI`** alarmı üretilir.

### 6. 🏰 Likidite Kaleleri (En Güçlü Destek & Direnç Duvarları)
Tüm emir defteri taranarak en yüksek hacimli alış seviyesi (**🛡️ Destek Kalesi**) ve satış seviyesi (**⚔️ Direnç Kalesi**) belirlenir; fiyata olan uzaklığı ($\pm\%\Delta$) ve dolar büyüklüğüyle sol panelin altında gösterilir.

### 7. 🤖 Otomatik Kuant Balina Eşiği Kalibrasyonu (`[a]`)
Farklı fiyat skalasındaki varlıklar (`BTC` ~\$68,000 vs `PEPE` ~\$0.000009) için sabit adet kısıtı kaldırılmıştır. **`[a]`** tuşu ile etkinleştirilen otomatik mod, tahtadaki ilk 20 kademedeki medyan likidite derinliğini ve anlık fiyatı baz alarak balina eşiğini dinamik kalibre eder.

---

## ⌨️ Klavye Kısayolları

| Tuş | İşlev | Açıklama |
| :---: | :--- | :--- |
| **`[q]`** / **`Esc`** / **`Ctrl+C`** | **Çıkış** | Uygulamayı güvenli şekilde kapatır ve terminali eski haline döndürür. |
| **`[Space]`** | **Dondur / Devam Et** | Canlı piyasa akışını dondurur (`[ ⏸️ DONDURULDU ]`) veya yeniden senkronize ederek devam ettirir. |
| **`[?]`** / **`[h]`** | **Kuant Rehberi** | Tüm kısayolların ve mikroyapı göstergelerinin (`OBI`, `CVD`, `Sweep`, `Spoof`, `Iceberg`) dahili Türkçe yardım penceresini açar. |
| **`[e]`** | **Borsa Değiştir** | Canlı veri akışını 4 büyük borsa arasında değiştirir: **`BINANCE`** $\rightarrow$ **`BYBIT`** $\rightarrow$ **`OKX`** $\rightarrow$ **`COINBASE`**. |
| **`[s]`** / **`[p]`** | **Çift Değiştir** | 32+ popüler parite (`BTC`, `ETH`, `SOL`, `BNB`, `XRP`, `DOGE`, `PEPE`, `SUI`, `WIF`, `ARB` vb.) arasında ileri/geri geçiş yapar. |
| **`[/]`** | **Canlı Sembol Ara** | Ekran ortasında interaktif arama kutusu açar; yazdığınız herhangi bir coini (örn. `pepe`, `sui`, `ena` $\rightarrow$ `ENAUSDT`) filtreleyip `Enter` ile bağlanır. |
| **`[a]`** | **Eşik Kalibrasyon Modu** | `[OTO]` Dinamik Dolar/derinlik adaptif kuant kalibrasyonu ile `[MANUEL]` mod arasında geçiş yapar. |
| **`[f]`** | **Filtre Eşiği** | Balina ve Spoof tespit eşiğini `$100k` $\rightarrow$ `$250k` $\rightarrow$ `$500k` $\rightarrow$ `$1M` $\rightarrow$ `$5M` arasında değiştirir. |
| **`[d]`** | **CVD Sıfırla** | Kümülatif Hacim Deltası (CVD) oturum sayacını sıfırlar. |
| **`[l]`** | **Gecikme & Telemetri** | Uçtan uca mikrosaniyelik/milisaniyelik gecikme (Avg/P99), paket hızı ve tampon sağlık monitörünü açar. |
| **`[x]`** | **Çapraz Borsa Lead-Lag** | Saat kayması kalibreli 4-borsa BBO makası, doğrudan arbitraj ve öncü borsa (`👑`) tablosunu açar. |
| **`[t]`** | **Gölge PnL & Alfa Karnesi** | Komisyon (`≥5 bps` Taker Fee) ve kayma (`1-2 kademe`) cezalı `5s / 30s / 60s` Net Alfa ve Net Win Rate modalını açar. |
| **`[k]`** | **60 Günde 2x Kasa & Kelly** | `Max 3x` kaldıraç tavanı, `%20` komisyon kalkanı, Anti-Martingale yarı-risk ve `-%3.0` şalter modalını açar (`[v]` kasa seçimi). |
| **`[m]`** | **FOMO Korumalı Alfa Tarayıcı** | 24 ana paritede `RVOL >= 2.5x` + Fiyat sıkışması + `Spread <= 4 bps` tarayıcısını açar; `Enter` ile seçili pariteye anında geçer. |
| **`[g]`** | **`%50 TP1` İşlem Bileti & 2x Eğrisi** | Parçalı kâr kilitleyen (`%50 TP1 + Risk-Free Breakeven`) işlem biletini ve `[ 💰 Kasa: $100 ──► $200 ]` 60 günlük 2x karnesini açar. |
| **`[b]`** | **Taktik Ses/Flaş Alarmı** | 15s üstel soğuma korumalı sesli zil ve terminal kenarlığı görsel flaş (Visual Flash) alarmını açıp kapatır. |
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
Spoof, Iceberg, OBI, CVD, Market Sweep, Destek/Direnç Kaleleri, Latency Tracker, dondurma modu, modal girdi izolasyonu ve çoklu borsa ayrıştırıcılarını doğrulayan **38 birim ve senaryo testini** çalıştırmak için:
```bash
cargo test
```

---

## 🗂️ Proje Mimarisi

```text
spoofhound/
├── Cargo.toml          # Paket tanımı (v0.3.0) ve sıfır-maliyetli bağımlılıklar (tokio, ratatui, crossterm, serde)
├── README.md           # Proje dokümantasyonu, mimari rehber ve TUI önizlemesi
├── todo.md             # 20 fazlık geliştirme yol haritası (Bölüm 1–4)
└── src/
    ├── main.rs         # Tokio asenkron görev orkestrasyonu, RAII terminal koruyucu ve 30 FPS döngüsü
    ├── config.rs       # 4 Borsa, 32+ parite, dinamik eşik modu ve akış hedefi yapılandırması
    ├── network.rs      # Çoklu borsa WebSocket adaptörleri ve LatencyTracker telemetri motoru
    ├── orderbook.rs    # L2 Emir Defteri, CVD Tracker, Spread, Kaleler ve OBI hesaplayıcı
    ├── detector.rs     # 👻 Spoofing, 🧊 Iceberg, 💥 Market Sweep ve ⚖️ OBI IDS dedektörü
    ├── recorder.rs     # CSV/JSONL kalıcı anomali kaydedici ve Replay motoru
    └── ui.rs           # Ratatui çift panelli TUI, arama/telemetri/rehber modalları ve klavye kontrolleri
```
