# 🐕‍🦺 SpoofHound — Sıfırdan İleri Seviyeye Geliştirme Yol Haritası (`todo.md`)

Bu doküman, [README.md](file:///c:/Users/efe/Desktop/spoofhound/spoofhound/README.md) içerisinde tanımlanan **Gerçek Zamanlı L2 Emir Defteri Anomalisi, Balina Spoofing ve Piyasa Manipülasyonu Tespit TUI** sisteminin:
- Tamamlanan çekirdek fazlarını (**v0.1.0 — Faz 1..6**),
- Tamamlanan çoklu borsa ve kayıt fazlarını (**v0.2.0 — Faz 7..10**),
- **Düşük Gecikmeli (Low-Latency) ve Misyon-Kritik Ticaret Altyapısı** ilkelerine dayalı, sistemi hiç bozmadan ve kafa karışıklığı yaratmadan eklenen **Kuant/Trader Düzeyinde Akıllı Kalibrasyon, CVD Emir Akışı, Gecikme Metrikleri ve Operasyonel Titizlik** fazlarını (**v0.3.0 — Faz 11..15**) içerir.

---

### 🏛️ Misyon-Kritik ve Düşük Gecikmeli Ticaret İlkelerimiz:
1. **Düşük Gecikmeli (Low-Latency) ve Sıfır Kilitlenme:** Ağ akışı (WebSocket), veri modeli (L2 Orderbook/CVD) ve TUI çizimi asenkron kanallarla (`tokio::sync::mpsc`) tamamen ayrık çalışır; hiçbir hesaplama ağ paketlerini geciktirmez.
2. **Kuantlar, Trader'lar ve Mühendisler İçin Ortak Dil:** Matematiksel OBI dengesizliği, Kümülatif Hacim Deltası (CVD), mikro-saniyelik olay gecikmeleri ve kalıcı denetim (audit) logları ile kurumsal seviye şeffaflık.
3. **Gecikmeye Duyarlı İş Yükleri (Latency-Sensitive Telemetry):** Borsa paket zaman damgası ile sistem işleme zaman damgası arasındaki mikrosaniye farkını (Event-to-Action Latency) anlık ölçümleme.
4. **Operasyonel Titizlik ve Dayanıklılık (Operational Rigor):** Sıfır çökme (panic-free), dinamik otomatik kurtarma (failover reconnect), veri bütünlüğü doğrulama ve geriye dönük hatasız simülasyon testleri.

---

# ✅ BÖLÜM 1: Çekirdek Sistem (v0.1.0 — Tamamlandı)

## 📦 Faz 1: Proje Kurulumu ve Temel Mimari
- [x] **1.1. Rust Projesini Başlatma:** `cargo init` ile projeyi oluşturma (Rust 1.80+, Edition 2021).
- [x] **1.2. `Cargo.toml` Bağımlılıklarını Tanımlama:** `tokio`, `tokio-tungstenite`, `futures-util`, `reqwest`, `serde`, `serde_json`, `ratatui`, `crossterm`, `chrono`, `anyhow`, `thiserror`.
- [x] **1.3. Modüler Klasör Yapısını Oluşturma:** `main.rs`, `config.rs`, `network.rs`, `orderbook.rs`, `detector.rs`, `ui.rs`.

> **💡 Bu Faz Ne İşe Yarar?**
> Uygulamanın iskeletini ve asenkron altyapısını kurar. Veri çekme (ağ), veri işleme (emir defteri ve anomali tespiti) ve ekran çizimi (TUI) birbirini kilitlemeden (non-blocking) ayrı iş parçacıklarında çalışabilsin diye temel mimariyi hazırlar.

---

## 🌐 Faz 2: Borsa Veri Akışı Katmanı (Sıfır API Anahtarı)
- [x] **2.1. WebSocket Bağlantı Yöneticisi (`network.rs`):** Binance Public WebSocket (`@depth@100ms` + `@aggTrade`) birleşik akışına sıfır API anahtarı ile bağlanma.
- [x] **2.2. L2 Emir Defteri Senkronizasyonu:** REST API üzerinden başlangıç Snapshot çekme ve `lastUpdateId` ile delta paketlerini kayıpsız senkronize etme.
- [x] **2.3. Bağlantı Dayanıklılığı ve Dinamik Akış Değişimi:** Otomatik yeniden bağlanma (auto-reconnect + yedek sunucu) ve dinamik parite geçişi.

> **💡 Bu Faz Ne İşe Yarar?**
> Hem bekleyen emirleri (`depth`) hem de gerçekleşen işlemleri (`aggTrade`) aynı anda milisaniyelik olarak çeker; böylece büyük bir duvarın gerçekten satılıp satılmadığını yoksa sahte olarak iptal mi edildiğini ayırt etmemizi sağlar.

---

## 📊 Faz 3: Yerel L2 Emir Defteri ve OBI Motoru
- [x] **3.1. Yüksek Performanslı Emir Defteri (`orderbook.rs`):** `BTreeMap` ve `OrderedPrice` tabanlı sıralı Alış (`Bids`) ve Satış (`Asks`) kademeleri.
- [x] **3.2. Temel Piyasa Metrikleri:** En iyi alış/satış kademeleri, anlık **Makas (Spread)** ve balina duvarı (`⚠️`) işaretleme.
- [x] **3.3. Emir Defteri Dengesizliği (OBI) Hesaplaması:** $\text{OBI} = \frac{V_{\text{bid}} - V_{\text{ask}}}{V_{\text{bid}} + V_{\text{ask}}}$ formülü ile `YÜKSELİŞ`, `DÜŞÜŞ`, `NÖTR` yön tespiti.

> **💡 Bu Faz Ne İşe Yarar?**
> Borsadan gelen ham sayısal güncellemeleri sıralı bir fiyat/miktar tablosuna dönüştürür ve o saniye tahtada alıcıların mı yoksa satıcıların mı baskın olduğunu hesaplar.

---

## 🚨 Faz 4: Manipülasyon ve Anomali Tespit Motoru (IDS)
- [x] **4.1. 👻 Balina Spoofing (Sahte Duvar) Tespiti (`detector.rs`):** Kısa sürede ($\le 5000\text{ ms}$) ve düşük doluluk oranıyla ($\le \%5.0$) iptal edilen balina duvarlarını yakalama.
- [x] **4.2. 🧊 Buzdağı (Iceberg) Emir Tespiti:** Görünür derinliği $3\times$ kat aşan kümülatif işlem hacmine rağmen tükenmeyen gizli kurumsal emirleri yakalama.
- [x] **4.3. ⚖️ OBI Kayması (Ani Baskı Değişimi) Tespiti:** Kısa zaman penceresinde $|\Delta\text{OBI}| \ge 0.70$ büyüklüğündeki sert mikro trend dönüşlerini yakalama.

> **💡 Bu Faz Ne İşe Yarar?**
> **SpoofHound'un beynidir.** İnsan gözünün `100ms` hızında yakalayamayacağı sahte duvar tuzaklarını ve gizli kurumsal alıcıları matematiksel olarak kanıtlar.

---

## 🖥️ Faz 5 & Faz 6: Terminal Arayüzü (Ratatui TUI), Kontroller ve Testler
- [x] **5.1. Çift Panelli TUI (`ui.rs`, `main.rs`):** Sol panelde hacim barlı (`████░░░░░░`) canlı L2 emir defteri ve `MAKAS`, sağ panelde zaman damgalı IDS anomali radarı.
- [x] **5.2. Klavye Etkileşimleri:** `[q]` çıkış, `[s]` çift değiştir, `[f]` filtre eşiği, `[c]` kayıtları temizle.
- [x] **6.1 & 6.2. Birim Testleri ve Bellek Optimizasyonu:** `VecDeque` (`max_logs = 200`) bellek sınırı ve 20 birim/simülasyon testi.

---
---

# ✅ BÖLÜM 2: Çoklu Borsa, Sembol Arama ve Kayıt Sistemi (v0.2.0 — Tamamlandı)

Aşağıdaki 4 faz, **SpoofHound**'u sadece 4 parite izleyen tek borsalı bir araç olmaktan çıkarıp; **tüm piyasa paritelerini arayabilen (`[/]`)**, **4 büyük borsayı (Binance, Bybit, OKX, Coinbase) canlı dinleyebilen (`[e]`)** ve **yakalanan manipülasyonları diske kaydedip geri sarabilen (`Replay Mode`)** profesyonel bir kurumsal analiz terminaline dönüştürmüştür.

---

## 🔍 Faz 7: Genişletilmiş Parite Havuzu (30+ Popüler Coin) ve `[/]` Canlı Sembol Arama Kutusu
- [x] **7.1. Genişletilmiş Popüler Parite Havuzu (`config.rs`):**
  - Mevcut 4 sembol yerine en yüksek hacimli **30+ ana kripto pariteyi** (`BTCUSDT`, `ETHUSDT`, `SOLUSDT`, `BNBUSDT`, `XRPUSDT`, `DOGEUSDT`, `ADAUSDT`, `AVAXUSDT`, `LINKUSDT`, `SUIUSDT`, `PEPEUSDT`, `TONUSDT`, `DOTUSDT`, `NEARUSDT`, `APTUSDT`, `ARBUSDT`, `OPUSDT`, `INJUSDT`, `FETUSDT`, `RENDERUSDT`, `WIFUSDT`, `BONKUSDT`, `SHIBUSDT`, `TRXUSDT`, `LTCUSDT`, `BCHUSDT`, `UNIUSDT`, `AAVEUSDT`, `TIAUSDT`, `SEIUSDT`, `ATOMUSDT`, `FILUSDT`) hızlı geçiş listesine ekleme.
  - `[s]` (sonraki parite) kısayoluna ek olarak **`[S]` / `[p]` (önceki parite)** desteğini ekleme.
- [x] **7.2. `[/]` Klavyeden Serbest Sembol Arama ve Otomatik Tamamlama Penceresi (`ui.rs`):**
  - Kullanıcı **`[/]`** tuşuna bastığında ekranın ortasında şık bir **Sembol Arama & Seçim Penceresi (Modal Popup)** açılması.
  - Kullanıcı klavyeden harf yazdıkça (örn. `pepe`, `sui`, `doge`, `arb`) hem 30+ popüler listeden hem de kullanıcının yazdığı özel parite adından (örn. `ENAUSDT` veya sadece `ena` yazarsa otomatik `ENAUSDT`'ye tamamlayarak) anlık filtreleme yapılması.
  - `↑` / `↓` yön tuşlarıyla eşleşen sonuçlar arasında gezinme, `Enter` tuşuyla seçilen sembole anında canlı bağlanma, `Esc` tuşuyla aramayı iptal etme.
- [x] **7.3. Arama Modu Durum Yönetimi ve Testleri:**
  - Arama penceresi açıkken (`is_searching_symbol = true`) yazılan harflerin (`q`, `s`, `f`, `c`) yanlışlıkla uygulamayı kapatmamasını veya kısayolları tetiklememesini sağlayan girdi izolasyonu.

> **💡 Bu Faz Ne İşe Yarar?**
> Seni sadece 4 coine mahkum olmaktan kurtarır. Piyasada o gün hangi altcoin hareketliyse (örneğin `PEPE`, `SUI`, `WIF`, `DOGE` veya yeni listelenen herhangi bir coin), kodu değiştirmeden doğrudan terminal ekranında **`/`** tuşuna basıp adını yazarak saniyesinde o coinin tahtasındaki balina duvarlarını ve spoofing hareketlerini izlemeni sağlar.

---

## 🌐 Faz 8: Çoklu Borsa Desteği (Binance + Bybit + OKX + Coinbase)
- [x] **8.1. Çoklu Borsa Mimarisinin Kurulması (`config.rs` & `network.rs`):**
  - `Exchange` enum yapısının tanımlanması:
    1. **`Binance`** (Spot L2 Depth `100ms` + `aggTrade`)
    2. **`Bybit`** (Spot V5 Public WebSocket `orderbook.50.<SYMBOL>` + `publicTrade.<SYMBOL>`)
    3. **`Okx`** (Public WebSocket V5 `books5` / `books` + `trades`, örn. `BTC-USDT`)
    4. **`Coinbase`** (Exchange Public WebSocket `level2_batch` / `ticker` + `matches`, örn. `BTC-USD`)
  - Sembol format dönüştürücüsü (`format_symbol`): Kullanıcı `BTCUSDT` seçtiğinde bunu Binance/Bybit için `BTCUSDT`, OKX için `BTC-USDT`, Coinbase için `BTC-USD` formatına otomatik çevirme.
- [x] **8.2. Borsa WebSocket Adaptörleri (Sıfır API Anahtarı):**
  - Her borsanın kendine özgü JSON paket yapısını (`Bybit snapshot/delta`, `OKX action: snapshot/update`, `Coinbase snapshot/l2update`) ortak `MarketEvent` (`DepthSnapshot`, `DepthDelta`, `Trade`) diline çeviren yüksek hızlı ayrıştırıcılar (parsers).
- [x] **8.3. `[e]` Kısayolu ile Canlı Borsa Değiştirme (`ui.rs`):**
  - Üst çubuğa aktif borsa göstergesi ekleme: `[ Borsa: BINANCE ]`, `[ Borsa: BYBIT ]`, `[ Borsa: OKX ]`, `[ Borsa: COINBASE ]`.
  - Kullanıcı **`[e]`** tuşuna bastığında uygulamayı kapatmadan anında bir sonraki borsanın WebSocket akışına geçme ve emir defterini sıfırlayıp yeni borsanın tahtasını çizme.

> **💡 Bu Faz Ne İşe Yarar?**
> Kripto piyasası tek bir borsadan ibaret değildir. Bazen bir balina **Binance**'te sahte satış duvarı koyarken asıl alımını **Bybit**, **OKX** veya kurumsal ABD borsası olan **Coinbase** üzerinden yapar. Bu faz, tüm bu borsaların kendi dillerini (farklı WebSocket protokollerini) tek bir ortak çatı altında toplar.

---

## 💾 Faz 9: Kalıcı Veri Kaydı (CSV / JSONL) ve Geri Sarma (Replay & İstatistik Modu)
- [x] **9.1. Gerçek Zamanlı Anomali Kaydedici (`recorder.rs`):**
  - Yakalanan her `👻 SPOOF`, `🧊 ICEBERG` ve `⚖️ OBI KAYMASI` olayını anında diske yazan modül:
    - **CSV Çıktısı (`logs/anomalies.csv`):** Excel, Python veya Pandas ile doğrudan açılıp analiz edilebilen tablo formatı.
    - **JSONL Çıktısı (`logs/anomalies.jsonl`):** Geri sarma (Replay) motorunun milisaniyesi milisaniyesine tekrar oynatabilmesi için yapılandırılmış olay kaydı.
  - **`[w]` Kısayolu:** Canlı kaydı açıp kapatma (`💾 Kayıt: AKTİF / KAPALI`).
- [x] **9.2. Geri Sarma (Replay Mode) ve Canlı İstatistik Paneli (`[r]` Kısayolu & `--replay`):**
  - Kaydedilmiş geçmiş anomalileri `logs/anomalies.jsonl` dosyasından okuyup IDS radarında yeniden yükleme (`[r]` tuşu veya komut satırından `--replay`).
  - **Canlı Oturum İstatistik Özeti:** Sağ panelin üstünde o ana kadar yakalanan toplam **👻 Spoof Sayısı ve Dolar Hacmi**, **🧊 Iceberg Sayısı** ve **⚖️ OBI Kayması Sayısı** sayaçlarını gösterme.

> **💡 Bu Faz Ne İşe Yarar?**
> Sen bilgisayar başında değilken veya başka bir işle uğraşırken **SpoofHound** arka planda saatlerce açık kalabilir. Bu faz sayesinde yakalanan hiçbir balina tuzağı uçup gitmez; hepsi saniyesi saniyesine diske kaydedilir.

---

## 🧪 Faz 10: Çoklu Borsa, Sembol Arama ve Replay Simülasyon Testleri
- [x] **10.1. Çoklu Borsa Ayrıştırıcı (Parser) Testleri:** Bybit, OKX ve Coinbase WebSocket JSON mesajlarının `MarketEvent` yapısına sıfır hatayla dönüştürüldüğünü doğrulayan testler.
- [x] **10.2. Sembol Arama (`[/]`) ve Kayıt/Replay (`recorder.rs`) Testleri:** Canlı arama modalı, otomatik USDT tamamlama ve CSV/JSONL kayıt-replay döngüsünün uçtan uca testleri (29/29 test başarıyla geçti).

---

# 📊 Hangi Faz Bize Ne Kazandırdı? (v0.2.0 Karşılaştırma Tablosu)

| Faz / Özellik | Önceki Durum (v0.1.0) | Tamamlanan Durum (v0.2.0) | Sana Sağladığı En Büyük Fayda |
| :--- | :--- | :--- | :--- |
| **Faz 7: 30+ Coin & `[/]` Arama** ✅ | Sadece 4 sabit parite vardı. | 30+ hazır popüler coin + **`[/]`** ile serbest arama. | Manipülasyonun yoğun olduğu altcoinleri (`PEPE`, `SUI`, `WIF`) saniyesinde izleyebilirsin. |
| **Faz 8: Çoklu Borsa (`[e]`)** ✅ | Sadece Binance vardı. | Binance + Bybit + OKX + Coinbase arasında **`[e]`** geçişi. | Farklı borsalardaki balina tuzaklarını anında karşılaştırabilirsin. |
| **Faz 9: CSV/JSONL Kayıt & Replay** ✅ | Kapatınca alarmlar siliniyordu. | Diske otomatik kayıt ve **`[r]`** ile geçmişi ekranda oynatma. | Bilgisayar başında değilken bile hiçbir anomaliyi kaçırmazsın. |
| **Faz 10: Simülasyon Testleri** ✅ | 20 test vardı. | 29 kapsamlı birim ve simülasyon testi. | Sıfır çökme (panic-free) kurumsal dayanıklılık. |

---
---

# ⚡ BÖLÜM 3: Düşük Gecikmeli Ticaret, Kuant Metrikleri ve Operasyonel Titizlik (v0.3.0 — Faz 11..15)

Aşağıdaki 5 yeni faz (**Faz 11 – Faz 15**), mevcut çalışan sistemi **hiç bozmadan**, hiçbir harici bağımlılık dayatmadan ve ekranı karmaşıklaştırmadan **SpoofHound**'u profesyonel bir HFT/Kuant ticaret masasının gereksinimlerine göre optimize eder:
1. **Kuant Kalibrasyonu:** Her varlık için otomatik dolar ve derinlik bazlı balina tespiti (`[a]`),
2. **Trader Emir Akışı:** Kümülatif Hacim Deltası (**CVD**) ve kademe süpüren agresif market sweep tespiti (`[d]`),
3. **Piyasa Yapısı:** Tahtadaki en güçlü kurumsal destek ve direnç kalelerinin (`🛡️ / ⚔️`) mikro özetlenmesi,
4. **Gecikmeye Duyarlı Telemetri & Titizlik:** Ağdan ekrana mikrosaniyelik gecikme (Latency Tracker), kuyruk doluluk oranı ve otomatik sağlık monitörü (`[l]`),
5. **Operasyonel Kontrol & Güven:** Ekranı dondurma (`[Space]`), tek tuşla dahili Türkçe rehber (`[?]`) ve geriye dönük doğrulama simülasyonları.

---

## 🎯 Faz 11: Kuant Düzeyinde Dinamik Balina Eşiği (USD & İstatistiksel Derinlik — `[a]` Kısayolu)
- [x] **11.1. Dolar Bazlı (USD Notional) ve Derinlik Adaptasyonu (`orderbook.rs` & `config.rs`):**
  - Kuant analistlerinin standart kabul ettiği `$ USD Notional` bazlı dinamik eşik motoru.
  - Sabit adet kısıtını kaldırıp anlık orta fiyat (`mid_price`) ve ilk 20 kademedeki medyan likidite derinliğini çarpan olarak kullanan adaptif kalibrasyon (`calculate_dynamic_whale_threshold`).
- [x] **11.2. `[a]` Kısayolu ve USD Değeri Gösterimi (`ui.rs`):**
  - **`[a]`** tuşu ile `🤖 Otomatik Dinamik Eşik (Auto-Calibrate)` ile `🖐️ Manuel Eşik` arasında kesintisiz geçiş (`ThresholdMode::Auto` vs `Manual`).
  - **`[f]`** tuşu ile hedef USD büyüklükleri (`$100K`, `$250K`, `$500K`, `$1M`, `$5M`) arasında dinamik geçiş.
  - Üst çubukta ve alt panelde kuant bilgilendirmesi: `Eşik (≥1.47 BTC (~$100k) [OTO])`.

> **💡 Bu Faz Ne İşe Yarar? (Kuant ve Trader Katkısı)**
> Farklı fiyat ve hacim skalasındaki coinlerde (`BTC` ~\$68,000 vs `PEPE` ~\$0.000009) manuel ayar yapma yükünü sıfırlayarak sahte balina alarmlarını (false positive) engeller.

---

## 🌊 Faz 12: Kümülatif Hacim Deltası (CVD) & Agresif Piyasa Baskını (Market Sweep) Tespiti
- [x] **12.1. Düşük Gecikmeli Canlı CVD Motoru (`orderbook.rs` & `detector.rs`):**
  - Gerçekleşen işlemlerden (`TradeEvent`) üretilen kümülatif alım/satım baskısı: $\text{CVD} = \sum V_{\text{taker\_buy}} - \sum V_{\text{taker\_sell}}$.
  - Son 60 saniyelik agresif alıcı/satıcı oranının (`% Alıcı vs % Satıcı`) canlı hesaplanması (`CvdTracker`).
- [x] **12.2. 💥 Kurumsal Piyasa Baskını (Whale Market Sweep) Tespiti (`detector.rs`):**
  - $\le 1500\text{ ms}$ gibi kısa bir zaman diliminde birden fazla fiyat kademesini süpüren büyük hacimli agresif market emirlerini yakalayarak radar panelinde **`💥 AGRESİF ALIM BASKINI`** / **`💥 AGRESİF SATIŞ BASKINI`** alarmı üretme.
- [x] **12.3. CVD Göstergesi ve `[d]` Kısayolu (`ui.rs`):**
  - Üst çubuğa minimalist CVD metriği: `[ CVD: +$1.4M (68% Alıcı) ]`.
  - **`[d]`** tuşu ile CVD kümülatifini sıfırlama (session reset).

> **💡 Bu Faz Ne İşe Yarar? (Kuant ve Trader Katkısı)**
> Pasif emir defteri (OBI) ile agresif emir akışı (CVD) arasındaki uyuşmazlıkları (Divergence) anında yakalamayı sağlar. Örneğin pasif satış duvarı varken arkada dev alıcıların piyasayı süpürdüğünü kanıtlar.

---

## 🏰 Faz 13: Likidite Kaleleri Analizörü (En Güçlü Destek & Direnç Duvarları)
- [x] **13.1. En Yüksek Hacimli Seviye Tespiti (`orderbook.rs`):**
  - Tüm emir defterini tarayarak en büyük likidite yoğunlaşmasına sahip **En Güçlü Alış Duvarı (Destek Kalesi)** ve **En Güçlü Satış Duvarını (Direnç Kalesi)** tespit etme (`find_liquidity_fortresses`).
  - Mevcut fiyata olan yüzdesel uzaklığı ($\pm\%\Delta$) ve toplam Dolar büyüklüğünü anlık hesaplama.
- [x] **13.2. Sol Panel Alt Özeti (`ui.rs`):**
  - Sol panelin altında tek satırda temiz ve şık kurumsal gösterim:
    `🛡️ Destek: 67,420.00 ($2.4M | -0.35%) │ ⚔️ Direnç: 68,150.00 ($3.1M | +0.72%)`.

> **💡 Bu Faz Ne İşe Yarar? (Kuant ve Trader Katkısı)**
> Trader'ların saniyeler içinde karar verirken fiyatın nerede takılabileceğini veya nerede büyük kurumsal likidite beklediğini tek bakışta görmesini sağlar.

---

## ⏱️ Faz 14: Gecikmeye Duyarlı Telemetri ve Operasyonel Titizlik Paneli (`[l]` Kısayolu)
- [x] **14.1. Uçtan Uca Gecikme Takipçisi (Event-to-Action Latency Tracker — `network.rs` & `ui.rs`):**
  - Borsanın WebSocket paketindeki zaman damgası (`exchange_ts`) ile sistemimizin paketi işleyip ekrana yansıttığı zaman (`local_ts`) arasındaki mikrosaniyelik gecikmeyi ($\Delta t$) anlık hesaplama.
  - Ortalama ve P99 gecikme metrikleri (`Avg: 18ms │ P99: 42ms`).
- [x] **14.2. Operasyonel Titizlik ve Sistem Sağlık Göstergesi (Health & Buffer Monitor):**
  - Asenkron `mpsc` kanallarının doluluk oranını (buffer utilization) izleyerek sıfır veri kaybını garanti altına alma.
  - Üst barda minimalist gecikme rozeti: `⏱️ Gecikme: 24ms │ Sağlık: %100`.
  - **`[l]`** tuşu ile detaylı teknik telemetri penceresini açıp kapama (WebSocket paket hızı/sn, bellek kullanımı, düşen paket sayısı).

> **💡 Bu Faz Ne İşe Yarar? (Mühendislik ve Operasyonel Güven)**
> "Gecikmeye duyarlı iş yükleri" ve "Operasyonel titizlik" gereksinimlerini doğrudan karşılar. Sistemin piyasayı ne kadar taze takip ettiğini şeffafça kanıtlar ve ekibin ticaret altyapısına olan güvenini pekiştirir.

---

## ⏸️ Faz 15: Operasyonel Kontrol (`[Space]` Dondurma), Türkçe Kuant Rehberi (`[?]`) ve v0.3.0 Simülasyonları
- [x] **15.1. `[Space]` ile Canlı Ekranı Dondurma / Devam Ettirme (Freeze Mode):**
  - Kritik bir piyasa anında trader'ın veya analistin tahtadaki sayıları inceleyebilmesi için tek tuşla dondurma (`⏸️ AKIŞ DONDURULDU — Devam için [Space]`).
- [x] **15.2. `[?]` / `[h]` İnteraktif Türkçe Kuant ve Kullanım Rehberi (`ui.rs`):**
  - Tüm kısayolların listesi ve ekrandaki metriklerin (`OBI`, `CVD`, `Market Sweep`, `Spoofing`, `Iceberg`, `Latency`, `Destek/Direnç`) profesyonel Türkçe açıklamaları.
- [x] **15.3. v0.3.0 Misyon-Kritik Simülasyon ve Regresyon Testleri:**
  - Dinamik USD eşikleme, CVD hesaplama, Market Sweep tespiti, gecikme hesaplayıcı ve dondurma durumlarının `cargo test` ile doğrulanması.

---

# 📊 Hangi Faz Bize Ne Kazandıracak? (v0.3.0 Karşılaştırma Tablosu)

| Faz / Özellik | Şu Anki Durum (v0.2.0) | Yapıldığında Ne Olacak? (v0.3.0) | Kuant, Trader ve Mühendise Katkısı |
| :--- | :--- | :--- | :--- |
| **Faz 11: Dinamik Eşik (`[a]`)** | Sabit 50 adet eşiği var. | Otomatik Dolar ($) ve derinlik bazlı balina eşiği. | Altcoinlerde sıfır yanlış alarm, anında doğru filtreleme. |
| **Faz 12: CVD & Market Sweep (`[d]`)** | Sadece pasif tahta (OBI) var. | Canlı Kümülatif Hacim Deltası ve Agresif Market Baskını. | Sahte duvarların arkasında piyasayı kimin süpürdüğünü kanıtlar. |
| **Faz 13: Likidite Kaleleri** | Sadece fiyata en yakın 12 kademe var. | En büyük Alış (Destek) ve Satış (Direnç) kalesi tek satırda. | Fiyatın dönebileceği kurumsal duvarları tek bakışta sunar. |
| **Faz 14: Gecikme Telemetrisi (`[l]`)** | Gecikme bilinmiyor. | Uçtan uca mikrosaniyelik gecikme ve sistem sağlık izleme. | Düşük gecikme ve operasyonel titizlik garantisi. |
| **Faz 15: Kontrol & Kuant Rehberi** | Ekran sürekli akar, kısayollar alt barda. | `[Space]` dondurma + `[?]` Türkçe rehber + Simülasyon testleri. | Operasyonel güven, kolay denetim ve hatasız ticaret kararları. |

---

# 🔀 Pull Request (PR) ve Çakışmasız (Conflict-Free) Geliştirme Planı

| PR Sırası | Branch Adı | Kapsadığı Dosyalar | Durum |
| :--- | :--- | :--- | :---: |
| **PR #1 – #6** | `v0.1.0 Core` | Çekirdek Sistem (L2, OBI, IDS, Ratatui TUI) | ✅ Merge Edildi |
| **PR #7** | `feat/phase7-symbol-search` | 30+ Parite & `[/]` Canlı Arama | ✅ Merge Edildi |
| **PR #8** | `feat/phase8-multi-exchange` | Bybit, OKX, Coinbase & `[e]` Geçişi | ✅ Merge Edildi |
| **PR #9** | `feat/phase9-recorder-replay` | CSV/JSONL Kayıt, İstatistik & Replay | ✅ Merge Edildi |
| **PR #10** | `feat/phase10-simulation-tests` | Simülasyon Testleri & v0.2.0 Dokümantasyon | ✅ Merge Edildi |
| **PR #11** | `feat/phase11-auto-whale-threshold` | `src/config.rs`, `src/orderbook.rs`, `src/detector.rs`, `src/ui.rs`, `todo.md` (`[a]` Kuant Eşik Kalibrasyonu) | ✅ Merge Edildi |
| **PR #12** | `feat/phase12-cvd-market-sweep` | `src/orderbook.rs`, `src/detector.rs`, `src/recorder.rs`, `src/ui.rs`, `todo.md` (CVD & `💥 Market Sweep`) | ✅ Merge Edildi |
| **PR #13** | `feat/phase13-liquidity-walls` | `src/orderbook.rs`, `src/ui.rs`, `todo.md` (`🛡️ Destek` & `⚔️ Direnç` Kaleleri) | ✅ Merge Edildi |
| **PR #14** | `feat/phase14-latency-telemetry` | `src/network.rs`, `src/ui.rs`, `src/main.rs`, `todo.md` (`[l]` Gecikme Takibi & Operasyonel Titizlik) | ✅ Merge Edildi |
| **PR #15** | `feat/phase15-operational-control-tests` | `src/ui.rs`, `README.md`, `todo.md` (`[Space]` Dondurma, `[?]` Rehber & Testler) | 🚀 Açıldı |
| **PR #16** | `feat/phase16-whale-fingerprinting` | `src/detector.rs`, `src/ui.rs`, `todo.md` (Balina Algoritma İmzası & Profilleme) | ⏳ Bekliyor |
| **PR #17** | `feat/phase17-cross-exchange-lead-lag` | `src/network.rs`, `src/orderbook.rs`, `src/ui.rs`, `todo.md` (`[x]` Çapraz Borsa Arbitraj & Fiyat Öncülüğü) | ⏳ Bekliyor |
| **PR #18** | `feat/phase18-microstructure-regimes` | `src/detector.rs`, `src/ui.rs`, `todo.md` (Short/Long Squeeze & Kurumsal Emilim Rejimi) | ⏳ Bekliyor |
| **PR #19** | `feat/phase19-audio-visual-alarms` | `src/ui.rs`, `src/config.rs`, `todo.md` (`[b]` Taktik Sesli Zil & Görsel Flaş Alarmı) | ⏳ Bekliyor |
| **PR #20** | `feat/phase20-shadow-pnl-alpha-engine` | `src/detector.rs`, `src/ui.rs`, `README.md`, `todo.md` (`[t]` Gölge PnL & Canlı Alfa Karnesi) | ⏳ Bekliyor |

> **🛡️ Altın Kural (Sıfır Çakışma):**
> Yeni bir faza geçmeden önce her zaman `git checkout main && git pull origin main` çalıştırılır ve yeni branch güncel `main` üzerinden (`git checkout -b <yeni-branch>`) açılır.

---
---

# 🚀 BÖLÜM 4: İleri Düzey Kuant Analitiği, Algoritmik Balina Profilleme ve Alfa Doğrulayıcı (v0.4.0 — Faz 16..20)

Aşağıdaki 5 yeni faz (**Faz 16 – Faz 20**), SpoofHound'un mevcut çalışan sağlam mimarisini **hiç bozmadan**, hiçbir harici ağır kütüphane dayatmadan ve sıfır gecikmeli HFT tasarımına sadık kalarak sistemi gerçek bir kurumsal Kuant Ticaret ve Prop Trading Masası yetenekleriyle donatır:
1. **Algoritmik Balina Profilleme:** Piyasa yapıcı ve avcı botların iptal hızı ve sipariş geometrisine göre sınıflandırılması,
2. **Çapraz Borsa Arbitraj & Fiyat Öncülüğü:** 4 borsa arasındaki anlık arbitraj makası ve Lead-Lag liderinin tespiti (`[x]`),
3. **Mikroyapı Rejimi & Sıkışma Radarı:** OBI, CVD ve likidite erimesi ile Short/Long Squeeze ve kurumsal emilim rejimlerinin belirlenmesi,
4. **Taktik Sesli & Görsel Alarm Motoru:** Kritik balina manipülasyonlarında terminal zili, görsel flaş ve webhook desteği (`[b]`),
5. **Gölge PnL & Sinyal Alfa Doğrulayıcı:** Tespit edilen her anomalinin ardından fiyat hareketini takip eden sanal emir simülasyonu ve canlı kâr/zarar oranı (`[t]`).

---

## 🧬 Faz 16: Balina Algoritma İmzası & Profilleyici (Whale Fingerprinting & Ghost Wall Tracker)
- [ ] **16.1. Algoritmik İmza Kümeleme Motoru (`detector.rs`):**
  - İptal edilen sahte duvarların (Spoof) ve gizli emirlerin (Iceberg) mikrosaniyelik yaşam döngüsünü (`cancellation_latency_ms`, `order_size_variance`, `depth_distance_bps`) analiz ederek balinanın algoritma türünü belirleme:
    1. `🤖 HFT Market Maker` (Ultra Hızlı İptal: $\le 150\text{ ms}$, fiyata yakın kademe oyunu)
    2. `🐋 Kurumsal TWAP/VWAP` (Eşit aralıklı, gizli emilimli Iceberg birikimi)
    3. `🎣 Katmanlı Avcı (Layering Spoof)` (Aynı anda birden fazla kademeye sahte yığınak yapan avcı)
- [ ] **16.2. Radar Panelinde Balina İmzası Gösterimi (`ui.rs`):**
  - IDS anomali kayıtlarının altında balina profilini net bir rozetle gösterme:
    `[01:02:11.402] 👻 SPOOF TESPİT EDİLDİ (ASK) ── [İmza: 🤖 HFT Market Maker (85ms)]`.

> **💡 Bu Faz Ne İşe Yarar? (Kuant ve Trader Katkısı)**
> Tahtadaki hareketin arkasında basit bir panikleyen bireysel yatırımcı mı, kurumsal bir fon mu yoksa piyasa yapıcı bot mu olduğunu anında deşifre eder.

---

## ⚡ Faz 17: Çapraz Borsa Arbitraj & Fiyat Öncülüğü Radarı (Lead-Lag & Spread Radar — `[x]` Kısayolu)
- [ ] **17.1. Çoklu Borsa Çapraz Fiyat İzleyicisi (`network.rs` & `orderbook.rs`):**
  - Arka planda bağlı olunan borsalar (Binance, Bybit, OKX, Coinbase) arasındaki anlık en iyi alış (Best Bid) ve en iyi satış (Best Ask) makasını ($\Delta P$) hesaplama.
  - Hangi borsanın fiyat hareketini ilk başlattığını (Lead-Lag Relationship) mikrosaniyelik zaman damgalarıyla tespit ederek "Öncü Borsa" (Price Discovery Leader) etiketleme.
- [ ] **17.2. Üst Barda Arbitraj Rozeti ve `[x]` Detay Modalı (`ui.rs`):**
  - Üst barda minimalist özet: `[ ⚡ Arb: +$12.50 (Coinbase Öncü) ]`.
  - **`[x]`** kısayolu ile tüm 4 borsanın anlık fiyatlarını, makas farklarını ve arbitraj derinliğini gösteren karşılaştırma penceresini açma.

> **💡 Bu Faz Ne İşe Yarar? (Kuant ve Trader Katkısı)**
> Kriptoda fiyat genellikle kurumsal borsalarda (Coinbase/Binance) önce kırılır, diğer borsalar saniyeler sonra takip eder. Bu faz, trader'a fırtınanın hangi borsadan başladığını göstererek önceden pozisyon alma üstünlüğü sağlar.

---

## 🌪️ Faz 18: Mikroyapı Rejim Tespiti & Sıkışma Radarı (Short/Long Squeeze & Absorption Detector)
- [ ] **18.1. Piyasa Rejimi Sınıflandırıcı (`detector.rs`):**
  - OBI (Pasif tahta), CVD (Aktif emir akışı) ve Likidite Kaleleri arasındaki uyuşmazlıkları (divergence) tarayan rejim motoru:
    1. `💥 SHORT SQUEEZE TEHLİKESİ:` Pasif satış kaleleri hızla çekilirken CVD'de devasa taker alım patlaması.
    2. `💥 LONG SQUEEZE TEHLİKESİ:` Destek duvarları silinirken taker satışların panikle artması.
    3. `🛡️ GİZLİ KURUMSAL EMİLİM (Absorption):` Dirençte devasa taker alımlara rağmen fiyatın yukarı gidememesi (gizli büyük satıcı karşılaması).
    4. `🕳️ LİKİDİTE BOŞLUĞU (Vacuum):` İlk 10 kademedeki toplam derinliğin medyanın %30 altına düşmesi (Flash Crash riski).
- [ ] **18.2. Sol Panel Canlı Rejim Rozeti (`ui.rs`):**
  - Emir defterinin üst başlığında dikkat çekici piyasa modu rozeti:
    `[ REJİM: 💥 SHORT SQUEEZE BEKLENTİSİ ]` veya `[ REJİM: 🛡️ GİZLİ EMİLİM ]`.

> **💡 Bu Faz Ne İşe Yarar? (Kuant ve Trader Katkısı)**
> Trader'ın sahte kırılımlara (fakeout) atlamasını önler ve piyasanın ne zaman bir squeeze ile patlayacağını önceden haber verir.

---

## 🔔 Faz 19: Taktik Sesli & Görsel Alarm Motoru (Audio Bell & Visual Flash — `[b]` Kısayolu)
- [ ] **19.1. Düşük Gecikmeli Terminal & Sistem Zili (`ui.rs`):**
  - Sıfır dış kütüphane bağımlılığı ile ANSI Terminal Bell (`\x07`) ve opsiyonel frekanslı ses sinyali motoru.
  - Yalnızca kritik önemdeki olaylarda (örneğin $\ge \$1\text{M}$ büyüklüğünde devasa spoofing veya `💥 Whale Market Sweep`) tetiklenen akıllı frekans filtresi (cooldown / spam koruması).
- [ ] **19.2. `[b]` Kısayolu ve Görsel Flaş (Visual Bell):**
  - **`[b]`** tuşu ile sesli alarmı açma/kapama (`🔔 Ses: AÇIK (≥$1M)` ⇄ `🔕 Ses: KAPALI`).
  - Terminal çubuğunda göz alıcı anlık renk değişimi (Visual Flash) ile sessiz çalışan profesyoneller için görsel alarm.

> **💡 Bu Faz Ne İşe Yarar? (Operasyonel Konfor ve Tepki Hızı)**
> Trader başka bir ekranda grafik incelerken veya başka bir işle meşgulken arkada milyon dolarlık bir manipülasyon olduğunda terminalden anında sesli/görsel uyarı alarak fırsatı veya tehlikeyi kaçırmaz.

---

## 🎯 Faz 20: Kuant Alfa Doğrulayıcı & Gölge PnL Simülatörü (Shadow Execution & Signal Efficacy — `[t]` Kısayolu)
- [ ] **20.1. Gölge Emir ve Alfa Takip Motoru (`detector.rs`):**
  - Tespit edilen her anomalinin ardından teorik bir işlem açarak sinyalin başarısını ölçen sanal masası:
    - `ASK Spoof Kalktı` $\implies$ Sanal Long açılır.
    - `BID Spoof Kalktı` $\implies$ Sanal Short açılır.
    - `💥 Alım Baskını` $\implies$ Sanal Momentum Long açılır.
  - Sinyalden sonraki $5\text{s}$, $30\text{s}$ ve $60\text{s}$ içerisindeki fiyat değişimini ($\Delta P$) ölçerek sanal kâr/zarar (Shadow PnL) ve başarı yüzdesi (Win Rate %) hesaplama.
- [ ] **20.2. `[t]` Kuant Alfa Performans Modalı (`ui.rs`):**
  - **`[t]`** tuşu ile açılan şeffaf alfa karnesi:
    - Toplam Sanal İşlem Sayısı: `142`
    - Sinyal İsabet Oranı (Win Rate): `%76.8`
    - Ortalama Alfa Kazancı: `+18.4 bps (Baz Puan)`
    - Kümülatif Sanal PnL: `+$6,420`
    - En Başarılı Sinyal Türü: `💥 Whale Market Sweep (%84.2 İsabet)`

> **💡 Bu Faz Ne İşe Yarar? (Kuant ve Strateji Üstünlüğü)**
> SpoofHound'un ürettiği alarmların sadece süslü yazılar olmadığını; gerçek piyasada tutarlı olarak fiyata yön verdiğini matematiksel olarak kanıtlar. Trader hangi sinyale ne kadar güvenebileceğini sayısal verilerle görür.

---

# 📊 Hangi Faz Bize Ne Kazandıracak? (v0.4.0 Karşılaştırma Tablosu)

| Faz / Özellik | Önceki Durum (v0.3.0) | Yapıldığında Ne Olacak? (v0.4.0) | Kuant, Trader ve Mühendise Katkısı |
| :--- | :--- | :--- | :--- |
| **Faz 16: Balina İmzası** | Sadece emir boyutu ve süresi var. | Balina algoritma türü etiketlenir (`HFT Bot`, `TWAP`, `Layering`). | Karşıdaki piyasa aktörünün niyetini ve kimliğini deşifre eder. |
| **Faz 17: Çapraz Borsa Lead-Lag (`[x]`)** | Tek borsa izleniyor. | 4 borsa arası anlık arb makası ve öncü borsa radarı. | Fiyat kırılımını ilk başlatan öncü borsayı anında yakalar. |
| **Faz 18: Squeeze & Rejim Radarı** | Metrikler ayrı ayrı okunuyor. | Birleşik rejim sınıflandırması (`Short Squeeze`, `Emilim`, `Vakum`). | Sahte kırılımlardan korur ve patlama anlarını önceden haber verir. |
| **Faz 19: Sesli & Görsel Alarm (`[b]`)** | Sadece ekrana bakınca görülüyor. | Milyon dolarlık olaylarda sesli zil (`\x07`) ve görsel flaş. | Ekrana bakılmadığında bile kritik balina tuzaklarını kaçırmaz. |
| **Faz 20: Gölge PnL & Alfa (`[t]`)** | Sinyallerin başarısı bilinmiyor. | Canlı sanal işlem simülatörü ve şeffaf Win Rate / PnL karnesi. | Alarmların para kazandırma oranını matematiksel olarak kanıtlar. |
