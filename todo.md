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
| **PR #20** | `feat/phase20-shadow-pnl-alpha-engine` | `src/detector.rs`, `src/ui.rs`, `README.md`, `todo.md` (`[t]` Gölge PnL & Canlı Alfa Karnesi) | ✅ Merge Edildi |
| **PR #21** | `feat/phase21-confluence-sniper-engine` | `src/detector.rs`, `src/orderbook.rs`, `src/ui.rs`, `todo.md` (Çoklu Faktör `A+` Sniper Sinyal & R:R Planlayıcı) | ✅ Merge Edildi |
| **PR #22** | `feat/phase22-kelly-2x-compounding-vault` | `src/config.rs`, `src/detector.rs`, `src/ui.rs`, `todo.md` (`[k]` 60 Günde 2x Bileşik Kasa, Kelly Boyutlandırma & Zarar Kesici) | ✅ Merge Edildi |
| **PR #23** | `feat/phase23-session-sweep-vwap-reclaim` | `src/orderbook.rs`, `src/detector.rs`, `src/ui.rs`, `todo.md` (TJR Likidite Avı, Seans High/Low Sweep & VWAP Mıknatısı) | 🚀 Açıldı |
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

## 🎯 Faz 21: Çoklu Faktör Konfluens & `A+` Sniper İşlem Planlayıcı (Multi-Factor Confluence & Anti-Stop-Hunt Planner)
> **⚠️ Acımasız Kuant Eleştirisi (İlk Tasarımın Kusuru ve Batırma Riski):**
> *Sabit `%0.15` kale arkası stop ve sabit `1:2.0 / 1:3.5 R:R` hedefi gerçek piyasada intihardır!* Balinalar sahte destek duvarını yem olarak koyar, fiyatı duvarın `%0.20` altına sarkıtıp herkesin stopunu patlatır (Stop Hunt), sonra yukarı sürer. Ayrıca önünde devasa gerçek satış kalesi varken hayali `3.5R` beklemek kazanan işlemi zarara çevirir.
- [x] **21.1. 5-Faktörlü Kurumsal Konfluens ve "Sahte Kale" Filtresi (`detector.rs` & `orderbook.rs`):**
  - 5 bağımsız kuant sinyalini `0..100` puanlık **Konviksiyon Skoru** altında birleştirme:
    1. **Manipülasyon Kanıtı (+30p):** Karşı tarafta `👻 Spoof` duvarının çekilmesi veya aynı yönde `🧊 Iceberg` emilimi.
    2. **Agresif Akış Onayı (+25p):** `💥 Market Sweep` veya 60s `CVD` alıcı/satıcı oranının $\ge \%65$ ile yönü desteklemesi.
    3. **Doğrulanmış Kale Zırhı (+20p):** Sadece tahtada en az `10+ saniye` hayatta kalmış ve kısmi işlem görmüş (**Spoof olmayan gerçek kurumsal kale**) duvarları Stop-Loss zırhı olarak kabul etme.
    4. **Çapraz Borsa Öncülüğü (+15p):** Faz 17 `Lead-Lag` radarında öncü borsanın (`👑 Coinbase/Binance`) hareketi onaylaması.
    5. **Mikro Yapı Rejimi Uyumu (+10p):** Faz 18 rejiminin `💥 Likidite Vakumu` veya `🛡️ Gizli Emilim` olması.
  - Yalnızca **Skor $\ge 80/100$** olan kurulumları **`🔥 A+ SNIPER SETUP`** olarak işaretleme.
- [x] **21.2. Mikro-Volatilite ($\sigma$) Uyarlamalı Stop-Loss ve Likidite Boşluğu (Liquidity Void) TP Hesaplayıcı (`ui.rs`):**
  - **Dinamik Stop-Hunt Korumalı SL:** Sabit yüzde yerine, doğrulanan kalenin arkasına son 60 saniyelik gerçekleşen mikro-volatilitenin ($\sigma_{\text{micro}}$) `2.5x` katı tampon bırakarak iğnelerden (wick) korunma.
  - **Gerçekçi Likidite Boşluğu Hedefleri (TP1 & TP2):** Sabit R:R dayatmak yerine, karşı taraftaki **Gerçek Direnç/Destek Kalesinin Hemen Önünü (`Kale - 2 tick`)** hedef alma; eğer karşı kale çok yakınsa ve net R:R `< 1.8` kalıyorsa işlemi **`⛔ ÖNÜ KAPALI (Düşük R:R) — GİRME`** diyerek otomatik veto etme!

> **💡 Bu İyileştirme Ne Sağlar?**
> Balinaların stop patlatma iğnelerine yem olmayı ve karşıdaki dev duvara çarpan işlemlerde kârı geri vermeyi engeller; önü gerçekten boş (`Liquidity Void`) olan işlemleri seçtirir.

---

## 🛡️ Faz 22: 60 Günde 2x Bileşik Kasa, Komisyon Kalkanı ve Anti-Martingale Kelly (`[k]` Kısayolu)
> **⚠️ Acımasız Kuant Eleştirisi (İlk Tasarımın Kusuru ve Batırma Riski):**
> *Klasik $\text{Pozisyon} = \frac{\text{Risk}}{\text{Stop Mesafesi}}$ formülü dar stoplarda (örn. `%0.15` stop) `$100` kasaya `$1,000` (`10x`) pozisyon açtırır!* `$1,000` pozisyonda gidiş-dönüş Taker komisyonu + kayma (`~12 bps` = `$1.20`), tek başına `$1.50` stop bütçesinin `%80`'ini komisyona yedirir! Üstelik kayıp serisinde sabit `%2` riskle devam etmek psikolojiyi ve kasayı eritir.
- [x] **22.1. Kaldıraç Tavanlı Kesirli Kelly ve Komisyon Erozyonu Filtresi (`config.rs` & `detector.rs`):**
  - Başlangıç sermayesi (`$100`, `$300`, `$1,000`) ve **60 Günlük `2x` (`+1.16%/gün`) Hedef Yörüngesi** motoru.
  - **Sert Kaldıraç Tavanı (`Max 3x Efektif Kaldıraç`) ve Komisyon Vetosu:**
    - Stop ne kadar dar olursa olsun pozisyon büyüklüğü kasanın maksimum **`3x`** katını (örn. `$100` kasada maks `$300` pozisyon) aşamaz.
    - Eğer gidiş-dönüş komisyon ve kayma maliyeti, beklenen brüt kârın **`%20`'sinden fazlaysa** sistem Taker girişi reddeder ve **`📌 MAKER (POST-ONLY) LİMİT EMİR KULLAN`** uyarısıyla sıfır/düşük komisyonlu limit giriş fiyatını verir.
  - **Anti-Martingale Dinamik Risk Kısıcı (Drawdown Throttling):**
    - Kasa zirvedeyken (`High-Water Mark`) işlem başı risk `%1.6`; üst üste 2 stop yenildiğinde risk otomatik olarak **`%0.8`'e (Yarıya)** düşürülür ve ancak net kârlı işlemle normale döner.
- [x] **22.2. Günlük Zarar Kesici Şalter (Circuit Breaker) ve `[k]` Kasa Modalı (`ui.rs`):**
  - Günlük net zarar **`-%3.0`** sınırına ulaştığında **`🔒 GÜNLÜK RİSK ŞALTERİ ATILDI (Sermaye Korumada)`** kilidi.
  - Günlük **`+1.16%` - `+2.0%`** hedef geçildiğinde **`✅ GÜNLÜK 2X BİLEŞİK HEDEF TAMAMLANDI (Kârı Koru)`** bildirimi ve `[k]` modalı.

> **💡 Bu İyileştirme Ne Sağlar?**
> Küçük kasayı (`$100`) borsa komisyonlarına yem etmekten ve kayıp serilerinde (cold streak) erimekten %100 kurtarır; kazandığında tam boyutta, kaybederken yarım boyutta işlem açtırarak pozitif asimetri yaratır.

---

## 🧲 Faz 23: 3-Aşamalı Seans Likidite Avı (Sweep $\rightarrow$ Emilim $\rightarrow$ Mikro-BOS) ve Anchored VWAP (`orderbook.rs` & `detector.rs`)
> **⚠️ Acımasız Kuant Eleştirisi (İlk Tasarımın Kusuru ve Batırma Riski):**
> *Fiyat seans dibini (`Session Low`) deldiği anda "Likidite süpürüldü, hemen Long aç!" demek, gerçek bir çöküşte düşen bıçağı tutmaktır!* Ayrıca uygulama yeni açıldığında 2 dakikalık veriden hesaplanan VWAP tamamen sahtedir ve yanlış yerde işlem açtırır.
- [x] **23.1. 3-Aşamalı "Sweep $\rightarrow$ Emilim $\rightarrow$ Mikro-BOS" Doğrulayıcı (`orderbook.rs` & `detector.rs`):**
  - Bir likidite süpürmesinin **Gerçek Dönüş (Reversal)** sayılması için 3 şartın sırasıyla gerçekleşmesi zorunluluğu:
    1. **Likidite Süpürmesi (Sweep):** Son `15dk / 1s` tepe veya dip seviyesinin delinmesi.
    2. **Kurumsal Emilim (Absorption):** Kırılım noktasında `🧊 Iceberg` veya karşıt `CVD` uyumsuzluğu ile satışın/alımın emilmesi.
    3. **Mikro Yapı Kırılımı (Micro-BOS / Reclaim):** Fiyatın süpürülen seviyenin içine geri dönüp ilk karşıt `Ask/Bid` kademesini hacimli kırması! (Bu 3. adım olmadan asla erken giriş sinyali üretilmez).
- [x] **23.2. Isınma Korumalı (Warm-Up Gated) Rolling VWAP ve $\pm 2\sigma$ Mıknatıs Bantları (`detector.rs` & `ui.rs`):**
  - Minimum örneklem/süre eşiğini doldurmuş güvenilir **Rolling VWAP** ve $\pm 1\sigma, \pm 2\sigma$ standart sapma bantları.
  - Fiyat $\pm 2\sigma$ bandı dışındayken 3-aşamalı `Sweep & Reclaim` gerçekleşirse kurulumu en yüksek öncelikli **`🧲 VWAP MIKNATIS DÖNÜŞÜ`** olarak işaretleme.

> **💡 Bu İyileştirme Ne Sağlar?**
> Sert şelale düşüşlerinde erken Long açıp stop olma ("düşen bıçağı tutma") hatasını sıfırlar; sadece balinanın dönüşü onayladığı (`Micro-BOS`) kanıtlı dip/tepeleri yakalar.

---

## 📡 Faz 24: "FOMO Korumalı" Patlama Öncesi Sıkışma & Hacim İvmesi Tarayıcı (`[m]` Kısayolu)
> **⚠️ Acımasız Kuant Eleştirisi (İlk Tasarımın Kusuru ve Batırma Riski):**
> *Çoktan `%10` yükselmiş coini "Sıcak Fırsat" diye listelemek, trader'ı tepeden mal alan "Çıkış Likiditesi (Exit Liquidity)" yapar!* Ayrıca makası (spread'i) açık ve tahtası sığ coinlere atlamak girdiğin saniye kaymadan zarar yazdırır.
- [x] **24.1. Patlama Öncesi Birikim (Pre-Breakout Ignition) ve Likidite Kalitesi Filtresi (`network.rs`):**
  - Arka planda 20+ ana pariteyi tararken çoktan uçmuş (aşırı uzamış) coinleri elemek ve şu **3 Altın Kriteri** sağlayanları en üste çıkarmak:
    1. **Hacim İvmesi (RVOL Spike):** İşlem hacmi son ortalamanın $\ge 2.5\times$ katına çıkmış,
    2. **Fiyat Sıkışması (Pre-Explosion Compression):** Fiyat henüz aşırı uzaklaşmamış (taze kırılım başlangıcı),
    3. **Sıkı Makas Kalitesi (Tight Spread Gate):** Anlık `Bid-Ask Spread <= 4.0 bps` (kayma olmadan girip çıkılabilir derin tahta).
- [x] **24.2. `[m]` Akıllı Alfa Tarayıcı Modalı ve FOMO Uyarı Etiketi (`ui.rs`):**
  - **`[m]`** penceresinde her coinin yanında **`🔥 ERKEN BİRİKİM (Girilebilir)`** veya **`⚠️ AŞIRI UZAMIŞ (FOMO Riski - Uzak Dur)`** durumunu gösterme ve `Enter` ile seçili pariteye anında geçme.

> **💡 Bu İyileştirme Ne Sağlar?**
> Hareket bittikten sonra tepeden trene atlama (FOMO) hastalığını bitirir; hacmin girdiği ama fiyatın henüz patlamadığı likit tahtaları saniyesinde önüne getirir.

---

## 🎫 Faz 25: Parçalı Kâr Kilitleyen (`%50 TP1 + Breakeven`) İşlem Bileti ve 60 Günlük 2x Eğrisi (`[g]` Kısayolu)
> **⚠️ Acımasız Kuant Eleştirisi (İlk Tasarımın Kusuru ve Batırma Riski):**
> *`TP1`'de kârın yarısını cebine koymadan doğrudan `TP2` bekleyen trader'ların `%80`'i, fiyat geri döndüğünde kârlı işlemi zararla kapatır!* Ayrıca fiyat hedefe sadece iğne attığında limit emrin dolduğunu varsaymak kağıt üstü yanılsamadır.
- [x] **25.1. Parçalı Kâr Kilitleme (`Scale-Out %50 TP1`) ve Kuyruk Korumalı İşlem Bileti (`recorder.rs` & `ui.rs`):**
  - **`[g]`** tuşuyla açılan aktif pozisyonda iki kademeli profesyonel çıkış motoru:
    - **1. Kademe (`TP1` — Net `1.5R - 2.0R`):** Fiyat `TP1` seviyesini komisyon/kayma payıyla geçtiğinde pozisyonun **`%50`'si otomatik olarak net kârla kapatılır** ve kalan `%50`'nin Stop-Loss seviyesi **`Giriş + Komisyon (Tam Risk-Free Breakeven)`** noktasına çekilir!
    - **2. Kademe (`TP2` veya İz Süren Kale Stopu):** Kalan `%50` pozisyon sıfır riskle `TP2` (`3.0R+`) hedefine taşınır.
- [x] **25.2. 60 Günlük `2x` ($100 $\rightarrow$ $200) Gerçekleşen Kasa Eğrisi ve Günlük Disiplin Karnesi (`ui.rs` & `README.md`):**
  - Üst barda ve `[k]`/`[g]` ekranında canlı bileşik büyüme takibi:
    `[ 💰 Kasa: $100.00 ──► $128.40 (+%28.4) │ 2x Hedef: %36 Tamamlandı (Gün 18/60) ]`.
  - Tüm sonuçların `logs/compounding_journal.csv` dosyasına kaydedilmesi ve uçtan uca simülasyon testleri.

> **💡 Bu İyileştirme Ne Sağlar?**
> Kâra geçmiş hiçbir işlemin tekrar zarara dönmesine izin vermez (`%50 TP1 + Risk-Free Stop`). Her gün ufak ama garantili net kârları üst üste koyarak 60 günde `2x` (`$100 -> $200`) hedefini matematiksel olarak kilitler.

---

# 🏛️ BÖLÜM 6: TJR & Smart Money Concepts (SMC) Mikro-Yapı Motoru (v0.6.0 — Faz 26..30)

Bu bölüm, [TJR_SYSTEM_DESIGN.md](file:///c:/Users/efe/Desktop/spoofhound/spoofhound/TJR_SYSTEM_DESIGN.md) mimarisinde tanımlanan **Sıfır Gecikmeli, İzole Gözlemci (Observer) Mimarili ve Matematiksel Doğrulamalı SMC/TJR Motorunu**, mevcut sıcak veri yolunu (`hot-path`) ve L2 emir defteri çekirdeğini hiç bozmadan sisteme entegre eder.

Sübjektif ve 1m/5m mum kapanışını bekleyen gecikmeli grafik çizimleri yerine; **L2 Likidite Havuzları (EQH/EQL)**, **CVD Absorpsiyon Onaylı Likidite Avı (Sweep)**, **Mikro Likidite Vakumu (Fair Value Gap - FVG)** ve **Piyasa Yapısı Kırılımı (MSS)** kavramlarını mikro-saniyelik deterministik kurallara dönüştürür.

---

## 🏛️ Faz 26: İzole TJR SMC Motoru & Dinamik Likidite Yoğunluk Bantları (`src/tjr.rs`)
> **⚠️ Acımasız Kuant Eleştirisi (Tekil Seviye & Gecikmeli Çizim Kusuru):**
> *1) TradingView üzerinde mum kapanışına bakarak çizgi çekmek en az 60-300 saniye gecikme yaratır; balina çoktan pozisyonu doldurup kaçmıştır.*  
> *2) Borsalar arası (Binance vs Bybit) fitil ve spread farkı nedeniyle PDH/EQH seviyelerini sabit tek bir dolar fiyatı sanmak intihardır; fiyat seviyeye 2 bps kala dönerse sinyali kaçırır, $1 aşarsa sahte ihlal sanır.*
- [x] **26.1. İzole TJR Gözlemci Çekirdeği (`src/tjr.rs`):**
  - Mevcut `network.rs` ve `orderbook.rs` hot-path'ine sıfır tahsisli (zero-allocation) maliyet getiren, sadece `MarketSweepEvent` ve ekstrem fiyat hareketlerinde tetiklenen `TjrEngine` modülünün yazılması.
  - `LiquidityLevelKind`: `EqualHighs` (EQH - Alıcı Stopları), `EqualLows` (EQL - Satıcı Stopları), `PreviousDayHigh` (PDH), `PreviousDayLow` (PDL), `SessionHigh` ve `SessionLow` havuzlarının takibi.
- [x] **26.2. Dinamik Likidite Yoğunluk Bandı & Kale Eşleştirmesi (`orderbook.rs` & `tjr.rs`):**
  - Tekil fiyat yerine $\pm 10\text{ bps}$ toleranslı **Likidite Yoğunluk Bandı (Liquidity Cluster Band)** kullanımı.
  - L2 tahtasındaki en kalın kurumsal limit emir blokları (`Liquidity Fortresses`) ile stop havuzlarının kesiştiği yüksek öncelikli `LiquidityPool` kayıtlarının tutulması.

> **💡 Bu İyileştirme Ne Sağlar?**
> Borsalar arasındaki fitil gürültüsüne takılmadan ve elle çizgi çizme ihtiyacı olmadan, balinaların perakende stoplarını patlatmak için hedeflediği likidite yoğunluk bölgelerini doğrudan L2 defterinden otomatik çıkarır.

---

## ⚡ Faz 27: Rejim Korumalı CVD Absorpsiyonu & Kırılım Ayrıştırıcı (Sweep vs Real Breakout)
> **⚠️ Acımasız Kuant Eleştirisi (Haber Akışı & Sahte Emilim Tuzağı Kusuru):**
> *Güçlü trend günlerinde veya ani haber akışlarında (FOMC/ETF) kurumsal emilim sanılan şey sadece büyük bir limit emrin doldurulmasıdır. Karşısına geçip sweep diye ters işlem açan trader likidasyon (çıkış likiditesi) olur!*
- [x] **27.1. Makro Rejim Korumalı (Regime Gated) Kırılım Ayrıştırıcı (`tjr.rs`):**
  - Realized volatilite normalin 3 katıysa veya piyasa `VacuumCascade` (şelale/roket) modundaysa ters yönlü sweep sinyallerini **otomatik veto etme**; sadece konsolidasyon ve dengeli rejimlerde sweep arama.
  - **Gerçek Kırılım (Real Breakout):** Seviye aşılırken agresif alışlar + $OBI > +0.70$ + $CVD$ yükselişi $\rightarrow$ Tuzak yok, trend devamı.
  - **Likidite Avı Tuzağı (Liquidity Sweep):** Seviye aşılırken yüksek hacimli agresif market emirlerine rağmen $CVD$ absorpsiyonu (fiyat ilerleyemiyor) + gizli Iceberg satıcı/alıcı + $OBI$'nin tersine dönmesi $\rightarrow$ **TJR Dönüş Kurulumu Tetiklendi!**
- [x] **27.2. İstatistiksel Güven Skoru (`Confidence Score 0..100`):**
  - Sweep büyüklüğü, emilen hacim tutarı ($USD$) ve karşıt emir defteri dengesizliğini birleştirerek `0..100` olasılık puanı üretme.

> **💡 Bu İyileştirme Ne Sağlar?**
> Trend günlerinde trenin önüne atlayıp ezilmeyi önler; sadece gerçek kurumsal emilimin ve tahta tıkanıklığının kanıtlandığı durumlarda ters yönde güvenli giriş sinyali üretir.

---

## 🕳️ Faz 28: Yenilenme Korumalı (Replenishment Gated) Mikro-FVG & Retest Motoru
> **⚠️ Acımasız Kuant Eleştirisi (Dolmayan Hayali Boşluk Kusuru):**
> *Perakende SMC trader'larının "fiyat her FVG'yi doldurmak zorundadır" inancı tam bir yanılgıdır! Güçlü piyasalarda fiyat o boşluğa asla geri dönmez; dönerse de çoğu zaman retest yapıp dönmek yerine stopu patlatıp geçer.*
- [x] **28.1. L2 Derinlik Boşluğu (Order Book Fair Value Gap) Tespiti (`tjr.rs`):**
  - Agresif piyasa baskınında (`Whale Market Sweep`) aniden sıfırlanan ve arkasında likidite boşluğu bırakan fiyat aralığını (`Vacuum Gap`) milisaniyelik hassasiyetle kaydetme.
- [x] **28.2. Yenilenme Hızı Filtresi (Replenishment Rate) & Zaman Aşımı:**
  - Boşluğun geçerli sayılması için piyasa yapıcı botların fiyatın önüne yeni destek duvarları ördüğünün (Replenishment) kanıtlanması; 30 saniye içinde test edilmeyen boşlukların geçersiz (abandoned gap) sayılarak iptal edilmesi.
  - Likidite vakumunun orta noktası ($CE - Consequent Encroachment / \%50$) ve sınırlarını mıknatıs retest hedefi olarak izleme.

> **💡 Bu İyileştirme Ne Sağlar?**
> Asla dolmayacak hayali limit emirlerle nakit bağlamayı ve sermaye kilitlemeyi engeller; yalnızca tahtanın arkadan desteklendiği kanıtlanmış dinamik FVG'leri hedefler.

---

## 🔄 Faz 29: Milisaniyelik Karşı İtme (Delta Reversal) & Düşük Stoplu MSS
> **⚠️ Acımasız Kuant Eleştirisi (Gecikmeli MSS & Ezilen R:R Oranı Kusuru):**
> *Sweep sonrası 1 dakikalık swing desteğinin kırılmasını beklemek (klasik MSS), fiyatın tepeden/dipten 30-50 bps uzaklaşmasına yol açar. Stop tepenin arkasına konduğunda stop mesafesi çok uzar, R:R oranı 1:3'ten 1:1.2'ye düşer ve komisyona yem olunur!*
- [x] **29.1. Mikro-Kademe Karşı İtme (Sub-Second Delta Reversal) Teyidi:**
  - Fiyatın uzak swing desteğini kırmasını beklemek yerine, L2 tahtasında ilk 3 kademede karşıt agresif emirlerin best bid/ask'e vurduğu anda erken giriş tamponu üretme.
  - Stop mesafesini sweep fitilinin hemen arkasına ($\sigma$ volatilite payıyla) daraltarak net **$R:R \ge 1:2.5$** oranını koruma.
- [x] **29.2. TJR Kurulum Modelleri (`TjrSetupKind`):**
  - `BullishSweepAndLong`: Seans dibi/EQL süpürüldü + alıcı absorpsiyonu + yukarı Delta Reversal + FVG hedefi.
  - `BearishSweepAndShort`: Seans tepesi/EQH süpürüldü + satıcı absorpsiyonu + aşağı Delta Reversal + FVG hedefi.

> **💡 Bu İyileştirme Ne Sağlar?**
> Hareket bittikten sonra gecikmeli girmek yerine dönüşü en dipte/tepede yakalar; Stop mesafesini minimumda tutarak yüksek R:R potansiyelini garantiye alır.

---

## 🖥️ Faz 30: "Trafik Işığı" Taktik HUD Paneli (`[y]` Kısayolu) & Uçtan Uca Doğrulama
> **⚠️ Acımasız Kuant Eleştirisi (Metin Kalabalığı & Analiz Felci Kusuru):**
> *Ekrana 6 satır teknik yazı dökmek canlı işlem anında trader'ı "Analysis Paralysis"e (karar verememe kilitlenmesine) sokar. Yazıyı okuyana kadar giriş fiyatı uçar gider!*
- [x] **30.1. TJR Taktik Trafik Işığı HUD Paneli (`ui.rs` - `[y]` Kısayolu):**
  - 1 saniyede karar verdiren renkli 3 aşamalı durum rozeti:
    - 🟢 **3/3 ONAYLI (GİRİŞE HAZIR):** `[ 🟢 TJR LONG: $68,100 │ SL: $67,980 │ TP: $68,450 (R:R 1:2.9) │ Skor: %84 ]`
    - 🟡 **EMİLİM BEKLENİYOR:** Sadece sweep var, CVD teyitsiz (Erken girme!).
    - 🔴 **TUZAK VETOSU:** Breakout veya VacuumCascade modu aktif (Ters işlem açma!).
- [x] **30.2. Uçtan Uca Simülasyon Testleri (`tests/tjr_tests.rs`):**
  - Sweep, CVD Absorpsiyonu, FVG retest ve Delta Reversal aşamalarını kapsayan en az 6 yeni simülasyon birim testi.

> **💡 Bu İyileştirme Ne Sağlar?**
> Canlı piyasa stresinde trader'ın metin okuyarak zaman kaybetmesini engeller; 1 saniyede rengine bakıp disiplinle karar vermesini sağlar.

---

## 🛑 ACIMASIZ KUANT GERÇEKLİK TOKADI: "BU SİSTEM CANLIDA NEDEN BATAR?"
> **⚠️ Hayal Kuran Perakende Trader Yalanları vs. Kurumsal HFT Gerçekleri:**
> 1. **"Limit Emir Fiyata Değdiği An Dolar" Yalanı (FIFO Kuyruk & Adverse Selection Felaketi):**
>    Ekrana `$68,100` giriş yazıp "aldım" sanmak en büyük kağıt üstü yanılgıdır. O kademede sırada 15 BTC beklerken sen en arkadasın! Fiyat seviyeye değip fırlarsa emrin DOLMAZ (kaçan fırsat). Fiyat ne zaman dolar? Piyasa senin üstünden silindir gibi geçip `$67,800`'e çöktüğünde dolar! Yani sadece stop olacak işlemlerin dolar; kazandıracaklar seni trene almadan uçar gider (**Adverse Selection**)!
> 2. **"Kağıt Üstünde $R:R \ge 2.5$" Yalanı (Slippage & Çift Komisyon Kapanı):**
>    $120 riskle girdiğin işlemde stop tetiklendiğinde piyasa emri atılır; kademe sığlığında 15 bps kayma (slippage) yersin. Giriş (%0.05) + Çıkış (%0.05) komisyonu eklenince 17.6 bps'lik kağıt riski gerçekte 42.6 bps'e çıkar! 1:2.9 R:R oranı gerçek dünyada 1:1.15'e iner. Komisyoncuya ve HFT'lere çalışırsın.
> 3. **"Tek Borsa Fitiliyle Balina Avı" Yalanı (Cross-Venue Likidite Dağılımı):**
>    Yalnızca Binance defterine bakıp "Seans Tepesi süpürüldü" diye Short'a atlamak intihardır. Bybit ve OKX'te kurumsal TWAP alımı akarken Binance'teki fitil sadece yerel bir arbitröz gürültüsüdür.
> 4. **"2 Ayda $100 -> $200 Hayali" & Monte Carlo Çöküş Spirali (Drawdown Ruin):**
>    Arka arkaya gelecek 4-5 kaçınılmaz stopta trader duygusal olarak kilitlenir veya intikam işlemine (revenge trading) girip kasayı sıfırlar. Günlük sert kayıp şalteri olmadan hiçbir hesap 60 gün hayatta kalamaz.

---

## 🎯 Faz 31: L2 Kuyruk Konumu (Queue Position) & Aleyhte Seçilim (Adverse Selection) Kalkanı
> **⚠️ Kuant Kusuru:** *Fiyat seviyeye dokunduğunda anında dolum varsayımı (Backtest Overfitting). Gerçekte limit emir sıranın arkasında kalır ve sadece piyasa patladığında dolar.*
- [x] **31.1. L2 FIFO Kuyruk Takip Simülatörü (`QueuePositionTracker`):**
  - Limit emir açıldığında o kademede önünde bekleyen pasif derinliği (`queue_ahead_usd`) hafızaya alma.
  - Sadece fiyatın seviyeye değmesi yetmez; arkasından gelen gerçek trade hacmi önündeki derinliği tükettiğinde dolum gerçekleşti sayma.
  - Fiyat seviyeden geri sektiğinde emri "Kaçan Fırsat / Unfilled" olarak işaretleyip peşinden piyasa emriyle kovalamayı kesin olarak engelleme.
- [x] **31.2. Aleyhte Seçilim (Adverse Selection) Hızlı İptal Mekanizması:**
  - Limit emir dolduktan sonraki ilk 500 ms içinde tahtada karşıt derinlik aniden çökerse pozisyonu başabaş noktasında (`Breakeven`) derhal iptal edip kaçma.

---

## 🌐 Faz 32: Çapraz Borsa Konsolide Likidite & Arbitraj Doğrulaması
> **⚠️ Kuant Kusuru:** *Tek bir borsanın fitiline inanıp ters yönde işlem açmak; diğer borsalarda devam eden kurumsal trendin önüne atılmaya neden olur.*
- [x] **32.1. 3-Borsalı Sweep Doğrulama Motoru (`CrossVenueSweepValidator`):**
  - Binance'teki likidite sweep olayını Bybit ve OKX L2 verileriyle eşzamanlı ($\pm 300\text{ ms}$) karşılaştırma.
  - Eğer en az 2 büyük borsada aynı seviye delinmemişse hareketi "Lokal Borsa Gürültüsü / Arbitraj Tuzağı" olarak işaretleyip işlemi veto etme (`LocalVenueNoiseVeto`).
- [x] **32.2. Lider Borsa Lead-Lag Zıplatma Filtresi:**
  - Lider borsada (OKX/Coinbase) agresif piyasa alış/satış akışı devam ederken takipçi borsada sweep tuzağı arama hatasını engelleme.

---

## 💸 Faz 33: Gerçekçi Kayma (Slippage) & Taker Komisyon Stres Testi
> **⚠️ Kuant Kusuru:** *Stop-Loss'un tam fitil arkasındaki fiyattan kaymasız çıkacağını varsaymak. Panik anında market stop 15-30 bps aşağıdan dolar.*
- [x] **33.1. Çok Kademeli Defter Kayma Hesaplayıcısı (`RealizedSlippageEngine`):**
  - Stop ve TP tetiklendiğinde tek sabit fiyat yerine, defterdeki ilk 3 derinlik kademesinin ağırlıklı ortalama fiyatını (`VWAP Execution`) baz alarak reel PnL hesaplama.
- [x] **33.2. Komisyon & Kayma Sonrası Net R:R Ön-Onayı (Pre-Trade Realized R:R Gate):**
  - Giriş Taker Komisyonu (%0.05) + Stop Taker Komisyonu (%0.05) + Beklenen Kayma ($\sigma \times 1.5$) düşüldükten sonra net $R:R < 1:2.0$ ise işlemi emir defterine iletmeden önce **veto etme**.

---

## 🛡️ Faz 34: Monte Carlo Kasa Çöküşü Kalkanı & Canlı Tilt / Revenge Kilit Şalteri
> **⚠️ Kuant Kusuru:** *Üst üste 3-4 stopta trader'ın psikolojik olarak dağılması ve $100 kasayı 2 gün içinde eritmesi.*
- [x] **34.1. Günlük Sert Zarar Şalteri (`DailyHardMaxDrawdown`):**
  - Gün içinde kasa `-%2.5` net zarar gördüğünde veya üst üste 3 işlem stop olduğunda terminali o gün için kilitleten (Revenge Trading & Duygusal Çöküş Kalkanı).
- [x] **34.2. Dinamik Kelly Pozisyon Küçültme (Streak Scaling):**
  - Kasa zirvesinden (High-Water Mark) geriye her `%1` çekilmede bir sonraki işlem riskini otomatik olarak `%50` oranında azaltan koruma mekanizması.

---

## 👻 Faz 35: HFT İptal & Hayalet Derinlik Takipçisi (`PhantomLiquidityFilter`)
> **⚠️ Kuant Kusuru:** *Kuyruktaki emirlerin trade olmadan milisaniyede iptal edilip (Pull/Spoof) buharlaşmasını görmemek. Sahte sıranın arkasında beklenirken toksik akışa yem olunur.*
- [x] **35.1. Kuyruk Buharlaşma & İptal Oranı Analizcisi (`QueueDepletionTracker`):**
  - Kademede bekleyen derinliğin gerçek trade akışıyla mı yoksa pasif emir çekilmesiyle (cancel) mi azaldığını ayrıştırma.
  - Eğer seviyedeki hacim %70+ oranında iptal ile eridiyse, sanal kuyruk konumunu derhal sıfırlama veya spoof tuzağı vetosu koyma.
- [x] **35.2. Mikro-Envanter Acil Boşaltma (Micro-Inventory Panic Bleed):**
  - Emir dolduktan hemen sonra karşı kademedeki derinlik çökerse başabaş beklemek yerine bir sonraki likit seviyeye anında acil IOC (Immediate or Cancel) emirle pozisyondan sıyrılma.

---

## ⏱️ Faz 36: Borsa Eşleme Motoru Zaman Eşitleme (`ExchangeTimestampAlignment`)
> **⚠️ Kuant Kusuru:** *Yerel bilgisayar saati ve ağ ping jitter'ı yüzünden Bybit/OKX'ten geç gelen paketlerin haksız yere "sweep gerçekleşmedi" diye veto edilmesi (False Negative Tuzağı).*
- [x] **36.1. Eşleme Motoru Zaman Damgası (`matching_engine_ms`) Hizalaması:**
  - Yerel socket geliş zamanını değil, borsa sunucularının ürettiği orijinal `event_time` (`E`) damgasını baz alarak saat kaymasını (NTP Drift) nötralize etme.
- [x] **36.2. Baz Fiyat Makası (Basis Spread) Normalizasyonu:**
  - Farklı borsalardaki mutlak dolar fiyatı farkını (Basis) elemine ederek, fiyata değil seans zirve/dibine olan uzaklık yüzdesine (`distance_bps`) göre çapraz sweep teyidi yapma.

---

## 🌊 Faz 37: Kaskad Likidasyon Kayması & Fonlama Maliyeti Amortismanı
> **⚠️ Kuant Kusuru:** *Stop anında oluşan perakende tasfiye şelalesini (Cascade Stop Run) ve vadeli işlemlerde saatlik fonlama oranının (Funding Drag) kârı eritmesini yok saymak.*
- [ ] **37.1. Kaskad Likidasyon Kayma Çarpanı (`CascadeSlippageMultiplier`):**
  - Stop seviyesindeki yoğunlukta sadece ilk 3 kademeyi değil, stop yığılmasının yaratacağı 10 kademelik şelale boşalmasını simüle eden dinamik kayma modeli.
- [ ] **37.2. Saatlik Fonlama Maliyeti Amortismanı (`FundingDragDeduction`):**
  - 8 saatlik fonlama maliyetini (`Funding Rate`) beklenen pozisyon tutma süresine göre net $R:R$ hesabından peşinen düşme; net kârı eziyorsa işlemi baştan engelleme.

---

## 📈 Faz 38: Akıllı Rejim Korumalı Dinamik Bileşik Kasa Motoru (`DynamicCompoundingKellyVault`)
> **⚠️ Kuant Kusuru:** *Sabit saat kilidinin kârlı trendleri kaçırması ve $100'dan $200'a giderken pozisyon boyutunun sabit dolar kalması yüzünden 2x bileşik büyümenin imkansızlaşması.*
- [ ] **38.1. Volatilite Sönümlenmesiyle Akıllı Kilit Açma (`RegimeDecayAutoUnlock`):**
  - 24 saat beklemek yerine; mikro yapı volatilitesi tarihsel medyana döndüğünde ve iki yönlü dengeli piyasa (`TwoSidedConsolidation`) rejimine geçtiğinde kilidi otomatik açma.
- [ ] **38.2. Gerçek 2x Bileşik Büyüme Boyutlandırıcısı (`TrueCompoundingSizer`):**
  - Her başarılı işlem sonrası büyüyen güncel net kasaya (`current_equity_usd`) göre pozisyon büyüklüğünü dinamik olarak yeniden hesaplayan, 60 günlük 2x hedefini matematiksel olarak garantiye alan boyutlandırıcı.

---

# 📊 Hangi Faz Bize Ne Kazandıracak? (v0.5.0 — 60 Günde 2x Karşılaştırma Tablosu)

| Faz / Özellik | İlk Tasarımdaki Zayıflık (Kusur) | Güçlendirilmiş Kurumsal Çözüm (v0.5.0) | `$100 -> $200` (2 Ayda 2x) Hedefine Doğrudan Katkısı |
| :--- | :--- | :--- | :--- |
| **Faz 21: `A+` Sniper & R:R Planı** | Sabit `%0.15` stop iğnelere yem olur; karşıdaki duvarı görmez. | `10s+` doğrulanmış kale zırhı, $\sigma$ volatilite tamponlu SL ve `Liquidity Void` TP. | Stop patlatma (Stop Hunt) tuzaklarına düşmeden yüksek R:R'lı net giriş verir. |
| **Faz 22: Kelly Kasa & Komisyon Kalkanı (`[k]`)** | Dar stopta aşırı kaldıraç açıp komisyona yem olur; kayıp serisinde erir. | `Max 3x` kaldıraç tavanı, `%20` komisyon vetosu, Anti-Martingale yarı-risk ve `-%3.0` şalter. | Komisyon erozyonunu ve üst üste stoplarda kasa çöküşünü %100 engeller. |
| **Faz 23: 3-Aşamalı Sweep & VWAP** | Tek iğnede erken girip düşen bıçağı tutar; ilk dakikalarda VWAP yanılır. | `Sweep -> Emilim -> Mikro-BOS` 3 aşamalı onay + Isınma korumalı VWAP $\pm 2\sigma$. | Şelale düşüşlerde ezilmeyi önler; sadece kanıtlanmış kurumsal dönüşleri yakalar. |
| **Faz 24: Pre-Pump Tarayıcı (`[m]`)** | Çoktan `%10` uçmuş coini önerip tepeden FOMO'ya sokar. | `RVOL >= 2.5x` + Fiyat sıkışması + `Spread <= 4 bps` filtresi ve FOMO uyarısı. | Tepeden mal almak yerine, hareket başlamadan hemen önceki likit tahtayı bulur. |
| **Faz 25: `%50 TP1` Bilet & 2x Eğrisi (`[g]`)** | `TP2` beklerken kârı geri verir; iğne değmesini dolum sanır. | `TP1`'de `%50` kâr kilitleme + `Breakeven+Fee` stop ve `$100 -> $200` bileşik karne. | Kâra geçen işlemin zarara dönmesini imkansız kılar; bileşik büyümeyi garantiye alır. |
| **Faz 26..30: TJR Smart Money (SMC) Motoru (`[y]`)** | Mum kapanışı beklemek 1-5 dk geciktirir; sübjektif çizimler yanıltır. | İzole `Observer` mimarisi, L2 likidite havuzları, anlık CVD absorpsiyonu ve mikro FVG/MSS. | Mum kapanışını beklemeden likidite tuzağını mikrosaniyede tespit edip kurumsal tarafta işlem açar. |
| **Faz 31: L2 Kuyruk & Adverse Selection** | Fiyata dokununca doldu sanır; kazandıranı kaçırıp sadece stop olanı doldurur. | FIFO kuyruk derinlik takibi (`queue_ahead_usd`) ve 500ms toksik akış başabaş çıkış kalkanı. | Sahte kağıt kârı yerine gerçek dolumları modeller; aleyhte seçilim kayıplarını sıfırlar. |
| **Faz 32: Çapraz Borsa Sweep Doğrulama** | Tek borsa fitiliyle ters işleme girer; diğer borsadaki trende ezilir. | 3 borsalı (Binance + Bybit + OKX) konsolide sweep teyidi ve Lead-Lag zıplatma filtresi. | Yerel borsa arbitröz gürültüsüne ve tuzak fitillere yem olmayı %100 engeller. |
| **Faz 33: Gerçekçi Slippage & Ücret Kapısı** | Stopun kaymasız çıkacağını sanır; komisyon ve kaymayla R:R 1.1'e çöker. | Çok kademeli VWAP defter kayması + Komisyon sonrası Net R:R < 2.0 ön-işlem vetosu. | Masadan kalkarken komisyoncuya ve kaymaya kâr kaptırmayı önler; net R:R'ı korur. |
| **Faz 34: Monte Carlo Kasa Çöküşü Kalkanı** | Üst üste 3-4 stopta trader intikam işlemine girip kasayı sıfırlar. | Günlük `-%2.5` sert şalter + Kasa çekilmesinde pozisyonu otomatik yarıya indirme. | Kötü piyasa rejiminde hesabın batmasını imkansız kılar; 60 günlük sağ kalımı garantiler. |
| **Faz 35: HFT İptal & Hayalet Derinlik** | Pasif derinliğin trade olmadan çekilmesini (pull) görmez; toksik akışa yakalanır. | `QueueDepletionTracker` iptal oranı analizi ve acil IOC mikro-envanter boşaltma. | Sahte spoof duvarlarının arkasında beklemeyi önler; HFT tuzaklarından kaçırır. |
| **Faz 36: Borsa Eşleme Motoru Zaman Hizalama** | Ağ gecikmesi ve ping jitter'ı yüzünden sweep teyidini haksız yere veto eder. | Sunucu `matching_engine_ms` zaman eşitlemesi ve Basis spread normalizasyonu. | Ping dalgalanmasında kârlı işlemleri kaçırmayı önler; %100 net eşzamanlı sweep yakalar. |
| **Faz 37: Kaskad Likidasyon & Fonlama Maliyeti** | Stop kaskadındaki 10 kademelik likidasyon kaymasını ve fonlama komisyonunu yok sayar. | `CascadeSlippageMultiplier` şelale modeli + Saatlik fonlama maliyeti amortismanı. | Panik satışlarında kasanın beklenmedik kaymayla delinmesini ve sessiz komisyon erozyonunu önler. |
| **Faz 38: Akıllı Rejim Korumalı Dinamik Kasa** | Sabit 24 saat kilitlenip kârlı trendi kaçırır; sabit dolarla 2x bileşik büyüme yapamaz. | Volatilite sönümlenmesinde akıllı kilit açma + Güncel net kasaya göre dinamik 2x boyutlandırıcı. | Piyasa düzeldiğinde fırsatları kaçırmaz; 60 günde matematiksel 2x bileşik büyümeyi tamamlar. |
