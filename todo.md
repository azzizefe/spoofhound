# 🐕‍🦺 SpoofHound — Sıfırdan İleri Seviyeye Geliştirme Yol Haritası (`todo.md`)

Bu doküman, [README.md](file:///c:/Users/efe/Desktop/spoofhound/spoofhound/README.md) içerisinde tanımlanan **Gerçek Zamanlı L2 Emir Defteri Anomalisi, Balina Spoofing ve Piyasa Manipülasyonu Tespit TUI** sisteminin hem tamamlanan çekirdek fazlarını (**v0.1.0 — Faz 1..6**) hem de sistemi profesyonel bir çoklu borsa terminaline dönüştüren yeni nesil yükseltme fazlarını (**v0.2.0 — Faz 7..10**) içerir.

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

# 🚀 BÖLÜM 2: İleri Seviye Yükseltme Yol Haritası (v0.2.0 — Faz 7..10)

Aşağıdaki 4 yeni faz, **SpoofHound**'u sadece 4 parite izleyen tek borsalı bir araç olmaktan çıkarıp; **tüm piyasa paritelerini arayabilen (`[/]`)**, **4 büyük borsayı (Binance, Bybit, OKX, Coinbase) canlı dinleyebilen (`[e]`)** ve **yakalanan manipülasyonları diske kaydedip geri sarabilen (`Replay Mode`)** profesyonel bir kurumsal analiz terminaline dönüştürür.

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

# 📊 Hangi Faz Bize Ne Kazandıracak? (v0.2.0 Karşılaştırma Tablosu)

| Faz / Özellik | Şu Anki Durum (v0.1.0) | Yapıldığında Ne Olacak? (v0.2.0) | Sana Sağlayacağı En Büyük Fayda |
| :--- | :--- | :--- | :--- |
| **Faz 7: 30+ Coin & `[/]` Arama** ✅ | Sadece 4 sabit parite (`BTC`, `ETH`, `SOL`, `BNB`) var. | 30+ hazır popüler coin + **`[/]`** tuşuyla istediğin her coini yazarak canlı arama. | Manipülasyonun en yoğun olduğu altcoin tahtalarını (`PEPE`, `SUI`, `WIF`, `XRP`, `DOGE`) anında açıp balina avlayabilirsin. |
| **Faz 8: Çoklu Borsa (`[e]`)** ✅ | Sadece **Binance** var. | **Binance + Bybit + OKX + Coinbase** arasında **`[e]`** tuşuyla canlı geçiş. | Balinaların hangi borsada sahte duvar koyup hangi borsada gerçek işlem yaptığını karşılaştırabilirsin. |
| **Faz 9: CSV/JSONL Kayıt & Replay** ✅ | Uygulamayı kapatınca yakalanan alarmlar siliniyor. | Tüm anomaliler otomatik `logs/anomalies.csv` & `.jsonl` dosyasına kaydedilir ve **`[r]`** ile geri yüklenir. | Bilgisayar başında değilken bile saatlerce balina hareketlerini kaydedip gün sonunda hangi fiyatta ne döndüğünü inceleyebilirsin. |
| **Faz 10: Simülasyon Testleri** ✅ | 20 birim testi mevcut. | 27 kapsamlı çoklu borsa, arama ve Replay birim testi. | Sıfır çökme (panic-free) ve kurumsal kalitede güvenilirlik. |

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

> **🛡️ Altın Kural (Sıfır Çakışma):**
> Yeni bir faza geçmeden önce her zaman `git checkout main && git pull origin main` çalıştırılır ve yeni branch güncel `main` üzerinden (`git checkout -b <yeni-branch>`) açılır.
