# 🐕‍🦺 SpoofHound — Sıfırdan İleri Seviyeye Geliştirme Yol Haritası (`todo.md`)

Bu doküman, [README.md](file:///c:/Users/efe/Desktop/spoofhound/spoofhound/README.md) içerisinde tanımlanan **Gerçek Zamanlı L2 Emir Defteri Anomalisi, Balina Spoofing ve Piyasa Manipülasyonu Tespit TUI** sisteminin tamamlanan çekirdek fazlarını (**v0.1.0 — Faz 1..6**), çoklu borsa ve kayıt fazlarını (**v0.2.0 — Faz 7..10**) ve sistemi bozmadan kafa karışıklığı yaratmadan bir üst lige taşıyan **Akıllı Kalibrasyon, CVD Emir Akışı ve Terminal Kullanılabilirlik** fazlarını (**v0.3.0 — Faz 11..14**) içerir.

Her fazın altında **o adımın tam olarak ne işe yaradığı**, **tamamlandığında sana ve sisteme ne katacağı**, **teknik olarak nasıl çalışacağı** ve **sonrasında hangi adıma geçileceği** detaylıca açıklanmıştır.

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
>
> **🚀 Bunu Yaparsak Ne İşe Yarayacak? (Sana Ne Kazandıracak?)**
> - **Altcoin Balina Avı:** Balina manipülasyonları (özellikle Spoofing ve sahte duvarlar) düşük/orta derinlikli altcoin tahtalarında (`PEPE`, `SUI`, `WIF`, `ARB`, `FET`) Bitcoin'e göre çok daha sık ve agresif yapılır. İstediğin altcoini anında açıp izleyebileceksin.
> - **Akıllı Tamamlama:** Sadece `sol` veya `pepe` yazıp `Enter`'a bastığında sistem otomatik olarak bunu `SOLUSDT` / `PEPEUSDT` formatına çevirip canlı WebSocket akışını başlatacak.
>
> **⏭️ Sonrasında Ne Yapmalıyız?**
> İstediğimiz her sembolü arayabildiğimize göre **Faz 8**'e geçip sadece Binance'i değil, dünyanın en büyük diğer 3 borsasını (**Bybit, OKX, Coinbase**) da sisteme bağlamalıyız.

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
>
> **🚀 Bunu Yaparsak Ne İşe Yarayacak? (Sana Ne Kazandıracak?)**
> - **Borsalar Arası Karşılaştırma:** Tek bir **`[e]`** tuşuyla `BTC` veya `SOL` tahtasına önce Binance'te, 1 saniye sonra Bybit'te, 1 saniye sonra OKX veya Coinbase'de bakabileceksin.
> - **Kesintisiz Erişim:** Bir borsanın WebSocket sunucusunda bakım veya bölgesel erişim kısıtlaması olduğunda tek tuşla diğer borsaya geçip analize devam edebileceksin.
> - **Mühendislik Seviyesi:** 4 farklı küresel borsanın gerçek zamanlı L2 WebSocket protokolünü tek bir Rust binary'sinde sıfır API anahtarıyla çalıştırmak CV ve GitHub için üst düzey bir "Multi-Exchange Market Data Engine" referansıdır.
>
> **⏭️ Sonrasında Ne Yapmalıyız?**
> 4 borsadan ve yüzlerce pariteden akan anomalileri yakaladığımıza göre, **Faz 9**'a geçerek bu yakalanan balina hareketlerini bilgisayarımıza kalıcı olarak kaydetmeli (`CSV` / `JSONL`) ve istediğimiz zaman geri sarıp izleyebilmeliyiz (`Replay Mode`).

---

## 💾 Faz 9: Kalıcı Veri Kaydı (CSV / JSONL) ve Geri Sarma (Replay & İstatistik Modu)
- [x] **9.1. Gerçek Zamanlı Anomali Kaydedici (`recorder.rs`):**
  - Yakalanan her `👻 SPOOF`, `🧊 ICEBERG` ve `⚖️ OBI KAYMASI` olayını anında diske yazan modül:
    - **CSV Çıktısı (`logs/anomalies.csv`):** Excel, Python veya Pandas ile doğrudan açılıp analiz edilebilen tablo formatı (`timestamp,exchange,symbol,anomaly_type,side,price,primary_qty,secondary_qty,notional_usd,duration_ms,fill_rate_pct,headline`).
    - **JSONL Çıktısı (`logs/anomalies.jsonl`):** Geri sarma (Replay) motorunun milisaniyesi milisaniyesine tekrar oynatabilmesi için yapılandırılmış olay kaydı.
  - **`[w]` Kısayolu:** Canlı kaydı açıp kapatma (`💾 Kayıt: AKTİF / KAPALI`).
- [x] **9.2. Geri Sarma (Replay Mode) ve Canlı İstatistik Paneli (`[r]` Kısayolu & `--replay`):**
  - Kaydedilmiş geçmiş anomalileri `logs/anomalies.jsonl` dosyasından okuyup IDS radarında yeniden yükleme (`[r]` tuşu ile geçmiş kayıtları ekrana getirme veya komut satırından `cargo run -- --replay logs/anomalies.jsonl` ile başlatma).
  - **Canlı Oturum İstatistik Özeti:** Sağ panelin üstünde o ana kadar yakalanan toplam **👻 Spoof Sayısı ve Dolar Hacmi**, **🧊 Iceberg Sayısı** ve **⚖️ OBI Kayması Sayısı** sayaçlarını gösterme.

> **💡 Bu Faz Ne İşe Yarar?**
> Sen bilgisayar başında değilken veya başka bir işle uğraşırken **SpoofHound** arka planda saatlerce açık kalabilir. Bu faz sayesinde yakalanan hiçbir balina tuzağı uçup gitmez; hepsi saniyesi saniyesine diske (`logs/anomalies.csv` ve `logs/anomalies.jsonl`) kaydedilir.
>
> **🚀 Bunu Yaparsak Ne İşe Yarayacak? (Sana Ne Kazandıracak?)**
> - **Kanıt ve Veri Analizi:** Gün sonunda `logs/anomalies.csv` dosyasını açıp *"Bugün BTCUSDT tahtasında hangi fiyat seviyesinde kaç milyon dolarlık sahte duvar çekilmiş, nerede gizli Iceberg alıcıları birikim yapmış?"* sorusunun tam listesini görebileceksin.
> - **Geri Sarma (Replay):** Geçmişte kaydedilen olayları tek tuşla (`[r]`) veya `--replay` komutuyla tekrar ekrana yükleyip inceleyebileceksin.
> - **Oturum İstatistikleri:** Ekranda anlık olarak *"👻 Spoof: 12 ($48.5M) │ 🧊 Iceberg: 4 │ ⚖️ OBI: 7"* gibi kümülatif özet metrikleri görebileceksin.
>
> **⏭️ Sonrasında Ne Yapmalıyız?**
> Tüm bu yeni özellikleri **Faz 10** ile kapsamlı birim ve entegrasyon testlerinden geçirip dokümantasyonu tamamlamalıyız.

---

## 🧪 Faz 10: Çoklu Borsa, Sembol Arama ve Replay Simülasyon Testleri
- [x] **10.1. Çoklu Borsa Ayrıştırıcı (Parser) Testleri:**
  - Bybit, OKX ve Coinbase WebSocket JSON mesajlarının `MarketEvent` yapısına sıfır hatayla dönüştürüldüğünü doğrulayan `cargo test` senaryoları.
- [x] **10.2. Sembol Arama (`[/]`) ve Kayıt/Replay (`recorder.rs`) Testleri:**
  - `[/]` arama kutusunda harf yazma, filtreleme, otomatik `USDT` tamamlama ve `Enter`/`Esc` davranışlarının test edilmesi.
  - Geçici dosya üzerinde CSV ve JSONL yazma/okuma (Replay) döngüsünün uçtan uca test edilmesi.

> **💡 Bu Faz Ne İşe Yarar?**
> Eklediğimiz 4 borsanın mesaj formatlarının, sembol arama penceresinin ve disk kayıt/replay sisteminin her koşulda hatasız çalıştığını matematiksel olarak garanti altına alır.

---

# 📊 Hangi Faz Bize Ne Kazandırdı? (v0.2.0 Karşılaştırma Tablosu)

| Faz / Özellik | Önceki Durum (v0.1.0) | Tamamlanan Durum (v0.2.0) | Sana Sağladığı En Büyük Fayda |
| :--- | :--- | :--- | :--- |
| **Faz 7: 30+ Coin & `[/]` Arama** ✅ | Sadece 4 sabit parite (`BTC`, `ETH`, `SOL`, `BNB`) vardı. | 30+ hazır popüler coin + **`[/]`** tuşuyla istediğin her coini yazarak canlı arama. | Manipülasyonun en yoğun olduğu altcoin tahtalarını (`PEPE`, `SUI`, `WIF`, `XRP`, `DOGE`) anında açıp balina avlayabilirsin. |
| **Faz 8: Çoklu Borsa (`[e]`)** ✅ | Sadece **Binance** vardı. | **Binance + Bybit + OKX + Coinbase** arasında **`[e]`** tuşuyla canlı geçiş. | Balinaların hangi borsada sahte duvar koyup hangi borsada gerçek işlem yaptığını karşılaştırabilirsin. |
| **Faz 9: CSV/JSONL Kayıt & Replay** ✅ | Uygulamayı kapatınca yakalanan alarmlar siliniyordu. | Tüm anomaliler otomatik `logs/anomalies.csv` & `.jsonl` dosyasına kaydedilir ve **`[r]`** ile geri yüklenir. | Bilgisayar başında değilken bile saatlerce balina hareketlerini kaydedip gün sonunda hangi fiyatta ne döndüğünü inceleyebilirsin. |
| **Faz 10: Simülasyon Testleri** ✅ | 20 birim testi mevcuttu. | 29 kapsamlı çoklu borsa, arama ve Replay birim testi. | Sıfır çökme (panic-free) ve kurumsal kalitede güvenilirlik. |

---
---

# 🧠 BÖLÜM 3: Akıllı Kalibrasyon, CVD Emir Akışı ve Terminal Kullanılabilirlik (v0.3.0 — Faz 11..14)

Aşağıdaki 4 yeni faz (**Faz 11 – Faz 14**), mevcut çalışan sistemi **hiç bozmadan** ve ekranı hiç karmaşıklaştırmadan **SpoofHound**'u bir üst lige taşır:
1. Farklı fiyatlı coinlere (`BTC` vs `PEPE` / `SOL`) geçildiğinde balina eşiğini **Dolar ($ USD) ve tahta derinliğine göre otomatik ayarlar (`[a]`)**,
2. Sadece bekleyen limit emirleri değil, tahtaya anlık vuran **Piyasa Alıcı/Satıcı Baskısını (CVD & Agresif Market Sweep)** ölçer (`[d]`),
3. Tahtadaki **En Güçlü Alış (Destek) ve Satış (Direnç) Kalelerini** tek satırda özetler,
4. Akan ekranı **`[Space]` ile dondurma (Pause)**, **`[?]` ile Türkçe Yardım Rehberi** ve **v0.3.0 Doğrulama Testlerini** sunar.

---

## 🎯 Faz 11: Otomatik Dinamik Balina Eşiği (USD & Derinlik Kalibrasyonu — `[a]` Kısayolu)
- [ ] **11.1. Dolar Bazlı (USD Notional) ve İstatistiksel Otomatik Kalibrasyon (`orderbook.rs` & `config.rs`):**
  - Mevcut sistemde sabit adet (`50.0`) olan balina eşiğinin yanına **Otomatik Dinamik Mod (`Auto-Calibrate`)** eklenmesi.
  - Otomatik mod açıkken sistemin anlık coinin fiyatına (`mid_price`) ve tahtadaki ilk 20 kademenin ortalama derinliğine bakarak o coin için gerçekçi balina duvarı eşiğini (örneğin hedef `$100,000 USD` karşılığı adet veya kademe ortalamasının $4\times$ katı) otomatik hesaplaması.
- [ ] **11.2. `[a]` Kısayolu ve USD Karşılığı Gösterimi (`ui.rs`):**
  - Kullanıcı **`[a]`** tuşuna bastığında `🤖 Otomatik Eşik (OTO)` ile `🖐️ Manuel Eşik` arasında tek tuşla geçiş yapabilmesi; **`[f]`** tuşuna bastığında ise eşik çarpanları / hedef USD büyüklükleri arasında gezinebilmesi.
  - Üst bilgi çubuğunda aktif balina eşiğinin hem **adet** hem de **yaklaşık Dolar ($)** karşılığının gösterilmesi (Örn: `Eşik: ≥1.50 BTC (~$102K) [OTO]`).

> **💡 Bu Faz Ne İşe Yarar?**
> Şu an `50.0` adet eşiği Bitcoin (`BTCUSDT`) için **~3.4 Milyon Dolar** demekken, `PEPE` veya `DOGE` açtığında **1 Dolar bile etmez** (bu yüzden ucuz bir altcoin açtığında ekrandaki her küçük emir balina gibi görünür). Bu faz sayesinde hangi coini açarsan aç (`BTC`, `SOL`, `PEPE`, `XRP`), sistem o coinin fiyatına ve tahta derinliğine göre **"Bu tahtada gerçek balina kaç adetten başlar?"** sorusunu kendi kendine hesaplar!
>
> **🚀 Bunu Yaparsak Ne İşe Yarayacak? (Sana Ne Kazandıracak?)**
> - **Sıfır Ayar Zahmeti:** `[/]` ile `BTC`'den `PEPE`'ye veya `SUI`'ye geçtiğin anda `[f]` tuşuyla uğraşmana gerek kalmaz; sistem otomatik olarak o coine uygun balina filtresini devreye sokar.
> - **Dolar Bazlı Netlik:** Emirlerin sadece kaç adet olduğunu değil, kaç bin/milyon dolarlık (`$100K`, `$1.2M`) güç taşıdığını anında görürsün.
>
> **⏭️ Sonrasında Ne Yapmalıyız?**
> Bekleyen pasif duvarları her coinde kusursuz filtrelediğimize göre, **Faz 12**'ye geçip tahtaya aktif olarak vuran piyasa alıcılarını ve satıcılarını (**CVD — Kümülatif Hacim Deltası**) ölçmeliyiz.

---

## ⚡ Faz 12: Canlı CVD (Kümülatif Hacim Deltası) & Agresif Piyasa Baskını (Market Sweep) Tespiti
- [ ] **12.1. Canlı CVD ve Agresif Alış/Satış Motoru (`orderbook.rs` & `detector.rs`):**
  - Borsadan akan her gerçek işlemde (`TradeEvent`) işlemin yönüne göre (`is_buyer_maker == false` ise **Agresif Piyasa Alımı**, `true` ise **Agresif Piyasa Satışı**) kümülatif hacim farkını (**CVD = Market Buy USD - Market Sell USD**) hesaplama.
  - Gerçekleşen işlemlerdeki **Alıcı / Satıcı Hakimiyet Oranını (`% Alıcı vs % Satıcı`)** canlı takip etme.
- [ ] **12.2. 💥 Agresif Balina Baskını (Whale Market Sweep) Tespiti (`detector.rs`):**
  - Kısa süre içinde (örn. `1500ms` pencerede) tek yönde balina eşiğini aşan devasa piyasa emirleri (tahtadaki kademeleri süpüren Market Buy / Market Sell bombardımanı) geldiğinde IDS radarında **`💥 AGRESİF ALIM BASKINI`** veya **`💥 AGRESİF SATIŞ BASKINI`** uyarısı üretme.
- [ ] **12.3. CVD Göstergesi ve `[d]` Sıfırlama Kısayolu (`ui.rs`):**
  - Üst bilgi çubuğuna veya emir defteri başlığına yalın bir **Canlı CVD & Alıcı/Satıcı Yüzdesi** göstergesi ekleme (`CVD: +$1.4M (%68 Alıcı)`).
  - **`[d]`** tuşu ile CVD sayacını istediğin an sıfırlama.

> **💡 Bu Faz Ne İşe Yarar?**
> `OBI` bize tahtada **bekleyen emirleri** (duvarları) gösterir; ancak fiyatı asıl hareket ettiren şey bekleyen emirler değil, **piyasa emriyle (Market Order) tahtaya vuran agresif alıcılar ve satıcılardır**. `CVD (Cumulative Volume Delta)`, o an piyasada gerçekten para sokup mal alanların mı yoksa panikle satanların mı üstün olduğunu gösterir.
>
> **🚀 Bunu Yaparsak Ne İşe Yarayacak? (Sana Ne Kazandıracak?)**
> - **Sahte Duvar vs Gerçek Alım Ayrımı:** Tahtada satış duvarı varken (`OBI` negatifken) eğer `CVD` hızla pozitife (`+$2M Alıcı`) gidiyorsa, bir balinanın o satış duvarını piyasa emirleriyle topladığını (yuttuğunu) anında yakalarsın!
> - **Anlık Sweep Yakalama:** Bir balina tek tuşla yüz binlerce dolarlık Market Buy attığında sağ panelde anında `💥 AGRESİF ALIM BASKINI` alarmı görürsün.
>
> **⏭️ Sonrasında Ne Yapmalıyız?**
> Hem bekleyen emirleri (OBI) hem vuran emirleri (CVD) gördüğümüze göre, **Faz 13** ile tahtanın en güçlü destek ve direnç kalelerini tek bakışta özetlemeliyiz.

---

## 🏰 Faz 13: En Güçlü Balina Duvarları Özeti (Canlı Destek / Direnç Kaleleri)
- [ ] **13.1. En Büyük Alış/Satış Duvarı Analizörü (`orderbook.rs`):**
  - Emir defterindeki tüm kademeler arasından en yüksek hacimli **En Güçlü Alış Duvarını (Destek Kalesi)** ve **En Güçlü Satış Duvarını (Direnç Kalesi)** anlık fiyata olan yüzdesel uzaklıklarıyla (`-%0.45`, `+%0.80`) ve Dolar karşılıklarıyla birlikte hesaplama.
- [ ] **13.2. Emir Defteri Alt Özeti (`ui.rs`):**
  - Sol panelin (Emir Defteri) en alt satırında ekranı hiç kalabalıklaştırmadan tek bakışta **En Büyük Alış Kalesi (Destek)** ve **En Büyük Satış Kalesi (Direnç)** fiyatını, dolar büyüklüğünü ve fiyata uzaklığını gösterme (Örn: `🛡️ Destek: 67,500.00 ($2.1M | -%0.4) │ ⚔️ Direnç: 68,200.00 ($3.4M | +%0.6)`).

> **💡 Bu Faz Ne İşe Yarar?**
> Kademeler saniyede 10 kez kayarken gözünle *"Şu an en büyük alış duvarı hangi fiyatta bekliyor, en büyük satış duvarı nerede?"* diye aramak zorunda kalmazsın. Sistem tüm tahtayı tarayıp en büyük destek ve direnç duvarını en altta senin için sabitler.
>
> **🚀 Bunu Yaparsak Ne İşe Yarayacak? (Sana Ne Kazandıracak?)**
> - **Hedef ve Stop Noktası Belirleme:** Fiyatın nereye çarpıp dönebileceğini (`🛡️ Destek`) veya nereyi kırarsa sert yükseleceğini (`⚔️ Direnç`) tek satırda görürsün.
>
> **⏭️ Sonrasında Ne Yapmalıyız?**
> Son adım olan **Faz 14**'te, akan ekranı dondurma (`[Space]`), uygulama içi Türkçe yardım penceresi (`[?]`) ve tüm yeni özelliklerin simülasyon testlerini tamamlamalıyız.

---

## ⏸️ Faz 14: Ekran Dondurma (`[Space]`), Türkçe Yardım Penceresi (`[?]`) ve v0.3.0 Simülasyon Testleri
- [ ] **14.1. `[Space]` ile Ekranı Dondurma / Devam Ettirme (Pause / Freeze Mode):**
  - Kullanıcı **`[Space]` (Boşluk)** tuşuna bastığında ekranın o anki görüntüsünü dondurma (`⏸️ EKRAN DONDURULDU — Devam için [Space]`), böylece hızla akan kademeleri veya yakalanan bir anomalinin rakamlarını rahatça okuyabilme.
  - Tekrar `[Space]` tuşuna basıldığında canlı akışa kaldığı yerden devam etme.
- [ ] **14.2. `[?]` / `[h]` Uygulama İçi Türkçe Rehber ve Kısayol Penceresi (`ui.rs`):**
  - Kullanıcı **`[?]`** veya **`[h]`** tuşuna bastığında ekranın ortasında açılan şık bir bilgi penceresi:
    - Tüm klavye kısayollarının listesi (`[/]`, `[e]`, `[a]`, `[f]`, `[d]`, `[w]`, `[r]`, `[Space]`, `[q]`),
    - Ekrandaki terimlerin (`OBI`, `CVD`, `Spoofing`, `Iceberg`, `Market Sweep`, `Destek/Direnç Kalesi`) ne anlama geldiğinin 1'er cümlelik net Türkçe açıklaması.
- [ ] **14.3. v0.3.0 Birim ve Simülasyon Testleri:**
  - Otomatik USD kalibrasyonu, CVD hesaplaması, Market Sweep tespiti, Destek/Direnç duvar analizi ve Yardım/Pause modlarının `cargo test` ile uçtan uca doğrulanması.

> **💡 Bu Faz Ne İşe Yarar?**
> Sistemi kullanırken hiçbir kısayolu veya terimi ezberlemek zorunda kalmazsın. **`[?]`** tuşuna bastığında her şeyin Türkçe açıklaması karşısına çıkar; **`[Space]`** tuşuna bastığında ise milisaniyelik akan ekranı dondurup sakin kafayla inceleme yapabilirsin.

---

# 📊 Hangi Faz Bize Ne Kazandıracak? (v0.3.0 Karşılaştırma Tablosu)

| Faz / Özellik | Şu Anki Durum (v0.2.0) | Yapıldığında Ne Olacak? (v0.3.0) | Sana Sağlayacağı En Büyük Fayda |
| :--- | :--- | :--- | :--- |
| **Faz 11: Otomatik Balina Eşiği (`[a]`)** | Sabit adet eşiği (`50.0`) var; altcoinlerde elle ayarlamak gerekiyor. | Coinin fiyatına ve tahta derinliğine göre **otomatik USD balina kalibrasyonu** (`[a]`). | `BTC`'den `PEPE` veya `SOL`'a geçtiğinde ayar yapmadan gerçek balina duvarlarını yakalarsın. |
| **Faz 12: Canlı CVD & Market Sweep (`[d]`)** | Sadece bekleyen limit emirler (`OBI`) görülüyor. | Gerçekleşen piyasa alım/satım farkı (**CVD**) ve **`💥 Agresif Baskın`** alarmları eklenir. | Sahte duvarların arkasında gerçekten mal mı toplanıyor yoksa satış mı yeniyor anında görürsün. |
| **Faz 13: Destek / Direnç Kaleleri** | Sadece fiyata en yakın 12 kademe listeleniyor. | Tahtadaki **En Güçlü Alış (Destek)** ve **En Güçlü Satış (Direnç)** duvarları en altta özetlenir. | Fiyatın hangi seviyeden dönebileceğini veya nerede dev duvar olduğunu tek bakışta okursun. |
| **Faz 14: `[Space]` Dondurma & `[?]` Rehber** | Ekran sürekli akıyor, kısayollar alt barda kısa yazıyor. | **`[Space]`** ile ekranı dondurma ve **`[?]`** ile tüm terimleri anlatan Türkçe Yardım Penceresi. | Hiçbir kafa karışıklığı yaşamadan tüm özellikleri ve terimleri uygulama içinde görürsün. |

---

# 🔀 Pull Request (PR) ve Çakışmasız (Conflict-Free) Geliştirme Planı

| PR Sırası | Branch Adı | Kapsadığı Dosyalar | Durum |
| :--- | :--- | :--- | :---: |
| **PR #1** | `docs/todo-roadmap` | `README.md`, `todo.md` | ✅ Merge Edildi |
| **PR #2** | `feat/phase1-core-setup` | `Cargo.toml`, `src/main.rs`, `src/config.rs` | ✅ Merge Edildi |
| **PR #3** | `feat/phase2-network-ws` | `src/network.rs`, `todo.md` | ✅ Merge Edildi |
| **PR #4** | `feat/phase3-orderbook-obi` | `src/orderbook.rs`, `todo.md` | ✅ Merge Edildi |
| **PR #5** | `feat/phase4-ids-detector` | `src/detector.rs`, `todo.md` | ✅ Merge Edildi |
| **PR #6** | `feat/phase5-ratatui-tui` | `src/ui.rs`, `src/main.rs`, `todo.md` | ✅ Merge Edildi |
| **PR #7** | `feat/phase7-symbol-search` | `src/config.rs`, `src/ui.rs`, `todo.md` (30+ Parite & `[/]` Canlı Sembol Arama) | ✅ Merge Edildi |
| **PR #8** | `feat/phase8-multi-exchange` | `src/config.rs`, `src/network.rs`, `src/ui.rs`, `src/main.rs`, `todo.md` (Bybit, OKX, Coinbase & `[e]` Geçişi) | ✅ Merge Edildi |
| **PR #9** | `feat/phase9-recorder-replay` | `src/recorder.rs`, `src/ui.rs`, `src/main.rs`, `.gitignore`, `todo.md` (CSV/JSONL Kayıt, İstatistik & Replay) | ✅ Merge Edildi |
| **PR #10** | `feat/phase10-simulation-tests` | `src/network.rs`, `src/recorder.rs`, `src/ui.rs`, `README.md`, `todo.md` (Simülasyon Testleri & v0.2.0 Dokümantasyon) | ✅ Merge Edildi |
| **PR #11** | `feat/phase11-auto-whale-threshold` | `src/config.rs`, `src/orderbook.rs`, `src/ui.rs`, `todo.md` (`[a]` Otomatik USD/Derinlik Balina Kalibrasyonu) | ⏳ Bekliyor |
| **PR #12** | `feat/phase12-cvd-market-sweep` | `src/orderbook.rs`, `src/detector.rs`, `src/ui.rs`, `todo.md` (Canlı CVD, Alıcı/Satıcı Oranı & `💥 Market Sweep`) | ⏳ Bekliyor |
| **PR #13** | `feat/phase13-liquidity-walls` | `src/orderbook.rs`, `src/ui.rs`, `todo.md` (`🛡️ Destek` & `⚔️ Direnç` En Güçlü Balina Kaleleri Özeti) | ⏳ Bekliyor |
| **PR #14** | `feat/phase14-pause-help-tests` | `src/ui.rs`, `README.md`, `todo.md` (`[Space]` Ekran Dondurma, `[?]` Türkçe Rehber & v0.3.0 Testleri) | ⏳ Bekliyor |

> **🛡️ Altın Kural (Sıfır Çakışma):**
> Yeni bir faza geçmeden önce her zaman `git checkout main && git pull origin main` çalıştırılır ve yeni branch güncel `main` üzerinden (`git checkout -b <yeni-branch>`) açılır.
