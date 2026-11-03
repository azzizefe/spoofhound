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
| **PR #15** | `feat/phase15-operational-control-tests` | `src/ui.rs`, `README.md`, `todo.md` (`[Space]` Dondurma, `[?]` Rehber & Testler) | ✅ Merge Edildi |
| **PR #16** | `feat/phase16-whale-fingerprinting` | `src/detector.rs`, `src/ui.rs`, `src/recorder.rs`, `todo.md` (Balina Algoritma İmzası & Profilleme) | ✅ Merge Edildi |
| **PR #17** | `feat/phase17-cross-exchange-lead-lag` | `src/network.rs`, `src/orderbook.rs`, `src/ui.rs`, `todo.md` (`[x]` Çapraz Borsa Arbitraj & Fiyat Öncülüğü) | ✅ Merge Edildi |
| **PR #18** | `feat/phase18-microstructure-regimes` | `src/detector.rs`, `src/ui.rs`, `todo.md` (Short/Long Squeeze & Kurumsal Emilim Rejimi) | ✅ Merge Edildi |
| **PR #19** | `feat/phase19-audio-visual-alarms` | `src/ui.rs`, `src/config.rs`, `todo.md` (`[b]` Taktik Sesli Zil & Görsel Flaş Alarmı) | ✅ Merge Edildi |
| **PR #20** | `feat/phase20-shadow-pnl-alpha-engine` | `src/detector.rs`, `src/ui.rs`, `README.md`, `todo.md` (`[t]` Gölge PnL & Canlı Alfa Karnesi) | 🚀 Açıldı |
| **PR #21** | `feat/phase21-confluence-sniper-engine` | `src/detector.rs`, `src/orderbook.rs`, `src/ui.rs`, `todo.md` (Çoklu Faktör `A+` Sniper Sinyal & R:R Planlayıcı) | ⏳ Bekliyor |
| **PR #22** | `feat/phase22-kelly-2x-compounding-vault` | `src/config.rs`, `src/detector.rs`, `src/ui.rs`, `todo.md` (`[k]` 60 Günde 2x Bileşik Kasa, Kelly Boyutlandırma & Zarar Kesici) | ⏳ Bekliyor |
| **PR #23** | `feat/phase23-session-sweep-vwap-reclaim` | `src/orderbook.rs`, `src/detector.rs`, `src/ui.rs`, `todo.md` (TJR Likidite Avı, Seans High/Low Sweep & VWAP Mıknatısı) | ⏳ Bekliyor |
| **PR #24** | `feat/phase24-multi-symbol-whale-radar` | `src/network.rs`, `src/ui.rs`, `todo.md` (`[m]` Çoklu Parite Fırsat Tarayıcı & Sıcak Coin Radarı) | ⏳ Bekliyor |
| **PR #25** | `feat/phase25-trade-ticket-equity-curve` | `src/recorder.rs`, `src/ui.rs`, `README.md`, `todo.md` (`[g]` Tek Tuş İşlem Bileti & 60 Günlük 2x Hedef Eğrisi) | ⏳ Bekliyor |

> **🛡️ Altın Kural (Sıfır Çakışma):**
> Yeni bir faza geçmeden önce her zaman `git checkout main && git pull origin main` çalıştırılır ve yeni branch güncel `main` üzerinden (`git checkout -b <yeni-branch>`) açılır.

---
---

# 🚀 BÖLÜM 4: İleri Düzey Kuant Analitiği, Algoritmik Balina Profilleme ve Alfa Doğrulayıcı (v0.4.0 — Faz 16..20)

Aşağıdaki 5 yeni faz (**Faz 16 – Faz 20**), SpoofHound'un mevcut çalışan sağlam mimarisini **hiç bozmadan**, hiçbir harici ağır kütüphane dayatmadan ve sıfır gecikmeli HFT tasarımına sadık kalarak sistemi gerçek bir kurumsal Kuant Ticaret ve Prop Trading Masası yetenekleriyle donatır:
1. **İstatistiksel Balina Algoritma İmzası:** Ağ gecikmesinden (TCP Jitter) arındırılmış iptal/işlem oranı (Cancel-to-Fill) ve yaşam döngüsü varyansı ile bot profilleme,
2. **Saat Kayması Kalibreli Çapraz Borsa Lead-Lag Radarı:** Borsa içi `exchange_ts` farkı ve asimetrik RTT telafisiyle gerçek öncü borsa ve arbitraj makası tespiti (`[x]`),
3. **Spot Likidite Vakumu ve Kurumsal Emilim Radarı:** OBI ve CVD divergence analizi ile sahte kırılımları eleyip ani derinlik çökmesi ve gizli arz bloklarını yakalama,
4. **Akıllı Soğuma Korumalı Taktik Alarm Motoru:** Alarm yorgunluğunu (Alert Fatigue) önleyen üstel soğuma (Exponential Cooldown) ve terminal görsel flaş/zil sistemi (`[b]`),
5. **Komisyon ve Kayma Cezalı Gölge PnL Motoru:** Kağıt üstü yanılsamaları sıfırlayan gerçekçi borsa komisyonu (Taker Fee) ve kayma (Slippage) düşülmüş Net Alfa karnesi (`[t]`).

---

## 🧬 Faz 16: İstatistiksel Balina Algoritma İmzası & Profilleyici (Statistical Whale Fingerprinting & Jitter Defense)
- [x] **16.1. Çok Değişkenli Algoritmik Kümeleme Motoru (`detector.rs`):**
  - Sabit milisaniye eşikleri yerine, ağ gecikmesi dalgalanmalarından arındırılmış (de-jittered) çok parametreli mikro yapı analizi:
    - **İptal / Gerçekleşme Oranı (Cancel-to-Fill Ratio):** $\frac{V_{\text{iptal}}}{V_{\text{işlem}} + 1.0}$
    - **Emir Boyutu Varyansı ($\sigma^2$):** Eşit dilimleme (TWAP) vs rastgele dağıtılmış (Smurfing / Jittered) emir geometrisi.
    - **Fiyata Göre Konum (Spread Offset in bps):** En iyi fiyata olan baz puan uzaklığı ve mikro trend korelasyonu.
  - Sınıflandırılan Algoritmik İmzalar:
    1. `🤖 HFT Market Maker Botu` (Düşük varyans, fiyata yapışık çift taraflı yüksek iptal hızı).
    2. `🐋 Kurumsal TWAP/VWAP Algoritması` (Düşük boyut varyanslı, periyodik kademe tazeleyen Iceberg birikimi).
    3. `🎣 Katmanlı Avcı (Layering Spoof)` (Birden fazla kademeye eş zamanlı sahte yığınak yapıp karşı tarafı süpüren avcı).
- [x] **16.2. Radar Panelinde İstatistiksel Balina İmzası Gösterimi (`ui.rs`):**
  - IDS anomali kayıtlarının altında filtrelenmiş balina imzasını ve güven skorunu gösterme:
    `[01:02:11.402] 👻 SPOOF TESPİT EDİLDİ (ASK) ── [İmza: 🤖 HFT Market Maker | Güven: %92]`.

> **💡 Bu Faz Ne İşe Yarar? (Kuant ve Trader Katkısı)**
> Sıradan ağ gecikmelerini veya panikleyen perakende emirleri balina zannetme yanılgısını (false positive) ortadan kaldırır; tahtadaki hareketin arkasındaki kurumsal oyuncunun gerçek algoritma profilini deşifre eder.

---

## ⚡ Faz 17: Saat Kayması Kalibreli Çapraz Borsa Lead-Lag Radarı (Calibrated Lead-Lag & Spread Radar — `[x]` Kısayolu)
- [x] **17.1. Göreceli Borsa Zaman Senkronizasyonu & Makas Takipçisi (`network.rs` & `orderbook.rs`):**
  - Yerel bilgisayarın asimetrik ping farkından (örneğin ABD Coinbase 120ms vs AB Binance 35ms) kaynaklanan **Ters Nedensellik (Inverted Causality)** hatasını önleme:
    - Borsaların kendi resmi WebSocket zaman damgaları (`exchange_ts`) ve RTT hareketli ortalaması üzerinden göreceli saat farkını ($\Delta t_{\text{rel}}$) kalibre etme.
    - Anlık En İyi Alış (Best Bid) ve En İyi Satış (Best Ask) makasını ($\Delta P$) hesaplama.
  - Asenkron Yük İzolasyonu: 4 borsadan gelen veri akışını ana UI thread'ini dondurmayacak şekilde hafifletilmiş Best-Level ring buffer üzerinden tüketme.
- [x] **17.2. Üst Barda Arbitraj Rozeti ve `[x]` Detay Modalı (`ui.rs`):**
  - Üst barda minimalist özet: `[ ⚡ Arb Makası: Bybit +$14.20 (Coinbase Öncü - Kalibreli) ]`.
  - **`[x]`** kısayolu ile tüm 4 borsanın anlık fiyatlarını, saat kayması düzeltilmiş lead-lag öncülük tablosunu ve net arbitraj farkını gösteren karşılaştırma penceresini açma.

> **💡 Bu Faz Ne İşe Yarar? (Kuant ve Trader Katkısı)**
> Kripto piyasasında fiyat kırılımları neredeyse her zaman bir öncü borsada (örneğin Coinbase Spot) başlar. Yanıltıcı yerel ping sürelerine aldanmadan gerçek öncü borsayı yakalayarak diğer borsalarda önceden pozisyon alma avantajı sağlar.

---

## 🌪️ Faz 18: Spot Likidite Vakumu ve Kurumsal Emilim Radarı (Spot Liquidity Vacuum & Absorption Detector)
- [x] **18.1. Spot Mikro Yapı Rejim Sınıflandırıcı (`detector.rs`):**
  - Spot piyasanın gerçeklerine uygun doğru finansal modelleme (vadeli piyasa verisi olmadan "Short Squeeze" yanılgısına düşmeyen kuant sınıflandırması):
    1. `💥 LİKİDİTE VAKUMU & BASKIN (Vacuum Cascade):` Pasif direnç/destek kaleleri aniden çekilirken CVD'de agresif alıcı/satıcı baskınının kademeleri süpürmesi (Sert yönlü patlama).
    2. `🛡️ GİZLİ KURUMSAL EMİLİM (Institutional Absorption):` Direnç kalesinde rekor taker alım hacmine rağmen fiyatın yukarı gidememesi (Görünmeyen devasa arz bloğu $\rightarrow$ Boğa Tuzağı riski).
    3. `🕳️ ANİ DERİNLİK ÇÖKMESİ (Flash Thinning):` İlk 10 kademedeki toplam derinliğin tarihsel medyanın %25 altına inmesi (Aşırı kayma ve ani iğne atma riski).
    4. `⚖️ DENGELİ PİYASA YAPICILIĞI (Two-Sided Consolidation):` OBI ve CVD'nin nötr bantta dengelendiği stabil rejim.
- [x] **18.2. Sol Panel Canlı Rejim Rozeti (`ui.rs`):**
  - Emir defterinin üst başlığında dikkat çekici piyasa rejimi rozeti:
    `[ REJİM: 🛡️ GİZLİ EMİLİM (Dirençte Satış) ]` veya `[ REJİM: 💥 LİKİDİTE VAKUMU ]`.

> **💡 Bu Faz Ne İşe Yarar? (Kuant ve Trader Katkısı)**
> Vadeli borsa kavramlarını spot tahtaya zorlamaz; trader'ın sahte kırılımlara (fakeout) atlamasını önler ve gizli kurumsal emilimlerin olduğu tuzak seviyeleri anında gösterir.

---

## 🔔 Faz 19: Akıllı Soğuma Korumalı Taktik Alarm Motoru (Smart Cooldown Audio & Visual Flash — `[b]` Kısayolu)
- [x] **19.1. Üstel Soğuma (Exponential Cooldown) ve Zil Motoru (`ui.rs`):**
  - Alarm Yorgunluğunu (Alert Fatigue) önleyen akıllı frekans filtresi: Aynı yöndeki anomalilerde peş peşe çalmayıp 15 saniyelik dinamik soğuma periyodu uygulama.
  - Windows Terminal'de ANSI Bell (`\x07`) sesinin varsayılan olarak kapalı olabilme riskine karşı çapraz platform yerel ses bildirimi desteği.
- [x] **19.2. `[b]` Kısayolu ve Görsel Flaş (Visual Bell):**
  - **`[b]`** tuşu ile açma/kapama (`🔔 Ses/Flaş: AÇIK (≥$1M - 15s Cooldown)` ⇄ `🔕 KAPALI`).
  - Terminal kenarlıklarında anlık parlak renk değişimi (Visual Flash) ile kulaklık takmayan veya ofiste çalışan profesyoneller için %100 güvenilir sessiz görsel alarm.

> **💡 Bu Faz Ne İşe Yarar? (Operasyonel Konfor ve Tepki Hızı)**
> Piyasa dalgalandığında terminali makinalı tüfek gibi öttürüp trader'ı çıldırtmaz; yalnızca gerçekten kritik milyon dolarlık kurumsal tuzaklarda akıllı soğuma ve görsel flaşla kullanıcıyı uyarır.

---

## 🎯 Faz 20: Gerçekçi Komisyon ve Kayma Cezalı Gölge PnL Motoru (Realistic Slippage & Fee Adjusted Shadow Alpha — `[t]` Kısayolu)
- [x] **20.1. Gerçekçi Sürtünme Maliyetli Gölge Simülatörü (`detector.rs`):**
  - Kağıt üstü yanılsamaları ("Paper Trading Fantasy") engelleyen kurumsal kuant doğrulama motoru:
    - Tespit edilen her sinyalde (Ask Spoof kalkışı $\rightarrow$ Long, Bid Spoof kalkışı $\rightarrow$ Short) teorik sanal pozisyon açılır.
    - **Taker Komisyonu Cezası:** Her sanal işleme borsa standardı olan en az **5 bps (%0.05)** komisyon maliyeti yansıtılır.
    - **Kayma (Slippage) Cezası:** Anlık tahta derinliğine ve spread'e bağlı olarak **1-2 kademe kayma** düşülür.
  - $5\text{s}$, $30\text{s}$ ve $60\text{s}$ vadesinde **Net PnL (bps ve USD)** ve **Net İsabet Oranı (Net Win Rate %)** hesaplanır.
- [x] **20.2. `[t]` Kuant Alfa Performans Modalı (`ui.rs`):**
  - **`[t]`** tuşu ile açılan şeffaf alfa karnesi:
    - Toplam Sinyal Sayısı: `142`
    - Brüt Win Rate: `%81.2` $\rightarrow$ **Net Win Rate (Komisyon & Kayma Sonrası): `%68.4`**
    - Net Kuant Alfa: `+11.8 bps`
    - Kümülatif Net Sanal PnL: `+$3,840`
    - En Karlı Sinyal Modeli: `💥 Whale Market Sweep (Net %74.1 İsabet)`

> **💡 Bu Faz Ne İşe Yarar? (Kuant ve Strateji Üstünlüğü)**
> "Kağıt üstünde karlı ama gerçekte komisyon ve kaymadan batan" sahte stratejileri eler. Trader'a hangi balina sinyalinin komisyonlar düşüldükten sonra bile net kâr bıraktığını şeffafça kanıtlar.

---

# 📊 Hangi Faz Bize Ne Kazandıracak? (v0.4.0 Karşılaştırma Tablosu)

| Faz / Özellik | Önceki Durum (v0.3.0) | Yapıldığında Ne Olacak? (v0.4.0) | Kuant, Trader ve Mühendise Katkısı |
| :--- | :--- | :--- | :--- |
| **Faz 16: İstatistiksel Balina İmzası** | Sabit süre tahmini yoktu. | Cancel-to-Fill oranı ve varyansla algoritma kümeleme (`HFT Bot`, `TWAP`, `Layering`). | Ağ gecikmesi kaynaklı yanıltıcı alarmları (false positive) sıfırlar. |
| **Faz 17: Kalibreli Lead-Lag (`[x]`)** | Tek borsa izleniyordu. | Saat kayması (NTP) düzeltilmiş çapraz borsa makası ve öncü borsa radarı. | Ping farkına aldanmadan fiyatı ilk başlatan kurumsal borsayı yakalar. |
| **Faz 18: Spot Likidite Vakumu** | Metrikler ayrı ayrı okunuyordu. | Spot piyasa dinamiklerine uygun rejim tespiti (`Likidite Vakumu`, `Gizli Emilim`). | Sahte kırılımları (boğa/ayı tuzakları) önceden haber verir. |
| **Faz 19: Akıllı Alarm (`[b]`)** | Sadece ekrana bakınca görülüyordu. | Üstel soğuma (15s cooldown) korumalı sesli zil ve görsel flaş (Visual Flash). | Alarm kirliliği yaratmadan kritik balina manipülasyonlarını bildirir. |
| **Faz 20: Net Alfa & Gölge PnL (`[t]`)** | Sinyallerin başarısı bilinmiyordu. | Komisyon (Taker fee) ve kayma (Slippage) cezalı net sanal PnL karnesi. | Kağıt üstü hayalleri silip gerçekte kâr bırakan alarmları kanıtlar. |

---
---

# 💰 BÖLÜM 5: 60 Günde 2x Sermaye Büyüme Motoru, A+ Sniper Tetiği ve Kelly Risk Kalkanı (v0.5.0 — Faz 21..25)

**Matematiksel Hedef ($100 $\rightarrow$ $200 / 2 Ayda 2x):**
60 günde sermayeyi **2 katına (`+100%`)** çıkarmak için kumar oynamaya veya 50x kaldıraçla kasa sıfırlamaya gerek yoktur. Bileşik büyüme formülüyle:
$$(1 + r)^{60} = 2.0 \implies r = 2^{1/60} - 1 \approx \mathbf{+1.16\% / \text{gün}}$$
Günde ortalama sadece **`+1.16%`** net bileşik getiri (veya işlem yapılan 35 aktif günde ortalama **`+2.0%`**), `$100` kasayı 60. günün sonunda **`$200.15`** seviyesine taşır.

Aşağıdaki **5 yeni faz (Faz 21 – Faz 25)**, mevcut sıfır gecikmeli HFT mimarisini **hiç bozmadan**, ham anomalileri doğrudan **Giriş (Entry) + Stop-Loss (SL) + Kâr Al (TP1/TP2) + Pozisyon Büyüklüğü ($)** içeren eksiksiz bir **2x Sermaye Büyütme Makinesine** dönüştürür:

---

## 🎯 Faz 21: Çoklu Faktör Konfluens & `A+` Sniper İşlem Planlayıcı (Multi-Factor Confluence & R:R Trade Planner)
- [ ] **21.1. 5-Faktörlü Kurumsal Konfluens Puanlayıcı (`detector.rs` & `orderbook.rs`):**
  - Tekil alarmlara körü körüne girmek yerine 5 bağımsız kuant sinyalini `0..100` puanlık bir **Konviksiyon Skoru** altında birleştirme:
    1. **Manipülasyon Kanıtı (+30p):** Karşı tarafta `👻 Spoof` duvarının çekilmesi veya aynı yönde `🧊 Iceberg` emilimi.
    2. **Agresif Akış Onayı (+25p):** `💥 Market Sweep` veya 60s `CVD` alıcı/satıcı oranının $\ge \%65$ ile yönü desteklemesi.
    3. **Pasif Kale Koruması (+20p):** Giriş fiyatının hemen arkasında güçlü bir `🛡️ Destek` veya `⚔️ Direnç` kalesinin bulunması (Stop-Loss zırhı).
    4. **Çapraz Borsa Öncülüğü (+15p):** Faz 17 `Lead-Lag` radarında öncü borsanın (`👑 Coinbase/Binance`) hareketi onaylaması.
    5. **Mikro Yapı Rejimi Uyumu (+10p):** Faz 18 rejiminin `💥 Likidite Vakumu` veya `🛡️ Gizli Emilim` olması.
  - Yalnızca **Skor $\ge 80/100$** olan kurulumları **`🔥 A+ SNIPER SETUP`** olarak işaretleme (düşük kaliteli gürültü sinyallerini filtreleme).
- [ ] **21.2. Otomatik Giriş, Yapısal Stop-Loss ve `1:2.5 R:R` Hedef Hesaplayıcı (`ui.rs`):**
  - Her `A+` sinyalde emir defterindeki likidite kalelerine göre milimetrik işlem planı üretme:
    - **Giriş (Entry):** Anlık `Best Ask / Best Bid` veya `Mid Price`.
    - **Yapısal Stop-Loss (SL):** Destek/Direnç kalesinin hemen arkası (`Kale Fiyatı ∓ %0.15 tampon`), maksimum kayıp sınırı ile korumalı.
    - **Kâr Al Hedefleri (TP1 & TP2):** Karşıt likidite kalesi önünde minimum **`1:2.0 R:R` (`TP1`)** ve **`1:3.5 R:R` (`TP2`)** net hedefler.
  - Sağ panelin üst kısmında canlı **`🎯 AKTİF A+ İŞLEM PLANI`** kutusu gösterimi.

> **💡 Bu Faz Ne İşe Yarar? (2 Ayda 2x Katkısı)**
> "Anomaliyi gördüm ama nereden girip nerede stop olacağım?" sorusunu tamamen bitirir. Sadece en yüksek kazanma ihtimalli (`A+`) kurulumlarda, balina kalesini sırtına zırh olarak alan düşük riskli / yüksek ödüllü (`1:2.5+ R:R`) hazır işlem planı verir.

---

## 🛡️ Faz 22: 60 Günde 2x Bileşik Kasa Yöneticisi, Kesirli Kelly ve Günlük Şalter (`[k]` Kısayolu)
- [ ] **22.1. Dinamik 2x Bileşik Büyüme ve Kesirli Kelly Pozisyon Boyutlandırıcı (`config.rs` & `detector.rs`):**
  - Başlangıç sermayesi (örn. `$100.00`, `$300.00`, `$1,000.00` — ayarlardan veya modaldan değiştirilebilir) ve **60 Günlük `2x` (`+1.16%/gün`) Hedef Yörüngesi** motoru.
  - **Kesirli Kelly (Quarter-Kelly) & Sabit Risk Formülü:**
    - İşlem başına kasa riskini otomatik olarak **`%1.5 - %2.0`** ile sınırlar (Örn: `$100` kasada işlem başına maksimum `-$1.50` stop riski).
    - Stop-Loss mesafesine göre (örn. `%0.50` stop mesafesi) girilmesi gereken **Tam Pozisyon Büyüklüğünü (`$300` Notional / `3x` İzole Kaldıraç veya Spot Miktar)** otomatik hesaplar:
      $$\text{Pozisyon Büyüklüğü (\$)} = \frac{\text{Kasa} \times \text{Risk \%}}{\text{Stop Mesafesi \% + Komisyon \%}}$$
- [ ] **22.2. Günlük Zarar Kesici Şalter (Daily Drawdown Circuit Breaker) ve `[k]` Kasa Modalı (`ui.rs`):**
  - **Sermaye Koruma Kalkanı:** Günlük net zarar **`-%3.5`** sınırına ulaşırsa sistem o gün için **`🔒 GÜNLÜK RİSK ŞALTERİ ATILDI (Sermaye Korumada)`** uyarısı vererek intikam işlemlerini (revenge trading) ve kasa erimesini engeller.
  - Günlük **`+1.16%` (veya `+2.0%`)** hedef tamamlandığında **`✅ GÜNLÜK 2X BİLEŞİK HEDEF TAMAMLANDI`** rozeti.
  - **`[k]`** kısayolu ile açılan **60 Günde 2x Kasa & Kelly Risk Yönetimi Modalı** (`Başlangıç: $100.00 -> Güncel: $134.20 | Gün 24/60 | Hedefin +%4.1 Önünde`).

> **💡 Bu Faz Ne İşe Yarar? (2 Ayda 2x Katkısı)**
> Küçük kasaların (`$100 - $500`) 2x yapamamasının 1 numaralı sebebi yanlış pozisyon boyutu ve tek bir kötü günde tüm haftanın kârını geri vermektir. Bu faz, her işlemde kaç dolarlık pozisyon açacağını matematiksel olarak hesaplar ve kötü günlerde şalteri indirerek 60 günlük bileşik büyümeyi garanti altına alır.

---

## 🧲 Faz 23: Seans Likidite Avı (TJR Sweep & Reclaim) ve Kurumsal VWAP Mıknatısı (`orderbook.rs` & `detector.rs`)
- [ ] **23.1. Seans Tepe/Dip Likidite Havuzu Süpürme (Liquidity Sweep & Reclaim) Dedektörü (`orderbook.rs`):**
  - Son `15dk / 1s / Seans` yüksek (`Session High`) ve düşük (`Session Low`) fiyat seviyelerini ve bu seviyelerdeki stop/likidite birikimini izleme.
  - **TJR / Kurumsal Tuzak Kırılımı (Turtle Soup / Liquidity Sweep):** Fiyatın seans tepesini/dibini birkaç baz puan delip stopları patlattıktan hemen sonra ters yönde `🧊 Iceberg` veya `💥 Market Sweep` ile kanal içine geri dönmesini (**Sweep & Reclaim**) yakalama.
- [ ] **23.2. Canlı Oturum VWAP (Hacim Ağırlıklı Ortalama Fiyat) ve Standart Sapma Bantları (`detector.rs` & `ui.rs`):**
  - Gerçekleşen tüm işlemlerden canlı $\text{VWAP} = \frac{\sum (P_i \cdot V_i)}{\sum V_i}$ ve $\pm 1\sigma, \pm 2\sigma$ standart sapma bantlarını hesaplama.
  - Fiyat $\pm 2\sigma$ aşırı sapma bandındayken gelen Spoof/Iceberg sinyallerini **"Yüksek İhtimalli Ortalamaya Dönüş (VWAP Magnet Reversal)"** olarak puanlama ve sol panelde VWAP uzaklığını gösterme.

> **💡 Bu Faz Ne İşe Yarar? (2 Ayda 2x Katkısı)**
> TJR ve prop trader'ların en yüksek isabet oranına (`>%72 Win Rate`) sahip olduğu "Likiditeyi Süpür -> Kurumsal Emilimi Gör -> VWAP'a Geri Dön" stratejisini doğrudan L2 emir defteri verisiyle otomatikleştirir.

---

## 📡 Faz 24: Çoklu Parite Sıcak Balina & Fırsat Tarayıcı (`[m]` Kısayolu — Multi-Symbol Alpha Scanner)
- [ ] **24.1. Arka Plan Çoklu Parite Volatilite ve Hacim Patlaması Tarayıcısı (`network.rs`):**
  - Ana WebSocket akışını hiç yavaşlatmadan, arka planda en yüksek hacimli 20+ ana paritenin (`BTC`, `ETH`, `SOL`, `BNB`, `XRP`, `DOGE`, `SUI`, `PEPE`, `WIF`, `FET`, `INJ`, `ENA` vb.) anlık hacim ivmesini (RVOL), makas daralmasını ve fiyat kırılımlarını hafifletilmiş REST/Ticker özetleriyle tarama.
- [ ] **24.2. `[m]` Sıcak Fırsat Radarı Modalı ve Tek Tuşla Sıcak Coine Atlama (`ui.rs`):**
  - **`[m]`** kısayolu ile hangi coinlerde o an balina hareketliliği ve yüksek volatilite olduğunu sıralayan **Sıcak Fırsat Tarayıcısı (Hot Alpha Scanner)** penceresini açma.
  - Listedeki en hareketli coine `Enter` tuşuyla saniyesinde geçiş yapma.

> **💡 Bu Faz Ne İşe Yarar? (2 Ayda 2x Katkısı)**
> `$100`'ı `$200` yapmak için ölü bir tahtada saatlerce beklememek gerekir. O saatte balinalar hangi coini (`SUI`, `PEPE`, `SOL`) hareketlendiriyorsa `[m]` radarı seni anında o tahtaya yönlendirir.

---

## 🎫 Faz 25: Tek Tuşla Sanal/Canlı İşlem Bileti ve 60 Günlük 2x Büyüme Karnesi (`[g]` Kısayolu)
- [ ] **25.1. `[g]` Tek Tuşla `A+` İşlem Bileti (Execution Ticket) ve Pozisyon Takipçisi (`recorder.rs` & `ui.rs`):**
  - Ekranda bir `A+ Sniper Setup` belirdiğinde **`[g]`** tuşuna basarak önerilen Giriş, Stop-Loss, TP1/TP2 ve Kelly pozisyon büyüklüğü ile işlemi anında **Aktif Pozisyon** olarak kaydetme ve canlı takip etme.
  - Fiyat `TP1`'e ulaştığında otomatik **"Risk-Free (Stop Girişe Çekildi)"** bildirimi, `TP2` veya `SL` olduğunda net kâr/zararı (`$`) 60 günlük `2x` kasasına işleme ve `logs/compounding_journal.csv` dosyasına kaydetme.
- [ ] **25.2. 60 Günlük `2x` ($100 $\rightarrow$ $200) Bileşik Büyüme Eğrisi ve İlerleme Çubuğu (`ui.rs` & `README.md`):**
  - Üst barda veya `[k]` / `[g]` panelinde canlı hedef ilerleme çubuğu:
    `[ 💰 Kasa: $100.00 ──► $128.40 (+%28.4) │ 2x Hedef: %36 Tamamlandı (Gün 18/60) ]`.
  - Tüm Faz 21–25 modüllerinin uçtan uca simülasyon ve regresyon testleri.

> **💡 Bu Faz Ne İşe Yarar? (2 Ayda 2x Katkısı)**
> Seni rastgele işlem açan bir kullanıcıdan, her gün `+1.16%` bileşik büyüme hedefine sadık kalan disiplinli bir fon yöneticisine dönüştürür. Hangi gün hedefin neresinde olduğunu ve `$100` kasanın `$200`'a adım adım nasıl yürüdüğünü canlı olarak kanıtlar.

---

# 📊 Hangi Faz Bize Ne Kazandıracak? (v0.5.0 — 60 Günde 2x Karşılaştırma Tablosu)

| Faz / Özellik | Şu Anki Durum (v0.4.0) | Yapıldığında Ne Olacak? (v0.5.0) | `$100 -> $200` (2 Ayda 2x) Hedefine Doğrudan Katkısı |
| :--- | :--- | :--- | :--- |
| **Faz 21: `A+` Sniper & R:R Planı** | Anomaliler tek tek listeleniyor. | 5 faktörlü konfluens skoru (`0-100`) + Otomatik Giriş, SL ve `1:2.5 R:R` TP planı. | Sadece en yüksek isabetli (`A+`) işlemlere, hazır stop ve kâr hedefiyle girmeni sağlar. |
| **Faz 22: Kelly Kasa & 2x Kalkanı (`[k]`)** | Pozisyon boyutu kullanıcıya bırakılmış. | `$100` kasa için otomatik pozisyon boyutu, `-%3.5` günlük zarar şalteri ve `+1.16%/gün` takipçisi. | Tek bir kötü günde kasanın erimesini %100 engeller; bileşik büyümeyi korur. |
| **Faz 23: Likidite Avı & VWAP** | Sadece anlık tahta derinliği var. | Seans High/Low likidite süpürmesi (TJR Sweep) + Kurumsal VWAP $\pm 2\sigma$ mıknatısı. | Dipten/tepeden en yüksek kazanma oranlı (`>%70`) dönüş işlemlerini yakalar. |
| **Faz 24: Çoklu Coin Tarayıcı (`[m]`)** | Tek bir seçili parite izleniyor. | Arka planda 20+ popüler coinde hacim ve volatilite patlaması taraması (`[m]`). | Hareketsiz tahtada vakit kaybetmeyip o an patlayan coine saniyesinde geçmeni sağlar. |
| **Faz 25: İşlem Bileti & 2x Eğrisi (`[g]`)** | İşlemler harici takip ediliyor. | `[g]` ile tek tuşla pozisyon takibi, otomatik SL/TP izleme ve `$100 -> $200` ilerleme barı. | Disiplini otomatikleştirir; 60 günlük 2x yolculuğunu kurumsal bir fon gibi yönetir. |
