# 🐕‍🦺 SpoofHound — Sıfırdan Geliştirme Yol Haritası (`todo.md`)

Bu doküman, [README.md](file:///c:/Users/efe/Desktop/spoofhound/spoofhound/README.md) içerisinde tanımlanan **Gerçek Zamanlı L2 Emir Defteri Anomalisi, Balina Spoofing ve Piyasa Manipülasyonu Tespit TUI** sistemini sıfırdan inşa etmek için gereken adımları, **her adımın ne işe yaradığını**, **tamamlandığında sisteme ne katacağını** ve **sonrasında ne yapılması gerektiğini** içerir.

---

## 📦 Faz 1: Proje Kurulumu ve Temel Mimari (İlk Yapılacaklar)
- [x] **1.1. Rust Projesini Başlatma:** `cargo init` ile projeyi oluşturma (Rust 1.80+, Edition 2021).
- [x] **1.2. `Cargo.toml` Bağımlılıklarını Tanımlama:**
  - `tokio` (Asenkron çalışma zamanı, kanallar, zamanlayıcılar)
  - `tokio-tungstenite` & `futures-util` (Düşük gecikmeli WebSocket akışı)
  - `reqwest` (Başlangıç L2 Orderbook REST snapshot'ı için)
  - `serde` & `serde_json` (JSON serileştirme/ayrıştırma)
  - `ratatui` & `crossterm` (Terminal kullanıcı arayüzü ve klavye kontrolleri)
  - `chrono` (Milisaniye hassasiyetli `[HH:MM:SS.mmm]` zaman damgaları)
  - `anyhow` / `thiserror` (Hata yönetimi)
- [x] **1.3. Modüler Klasör Yapısını Oluşturma:**
  - `src/main.rs` — Uygulama giriş noktası ve görev (task) orkestrasyonu
  - `src/config.rs` — Çalışma zamanı ayarları (`BTCUSDT`, `100ms`, `$500k` filtre eşiği)
  - `src/network.rs` — Borsa WebSocket & REST istemcisi (Sıfır API anahtarı)
  - `src/orderbook.rs` — L2 Emir Defteri veri yapısı ve OBI hesaplama motoru
  - `src/detector.rs` — IDS Anomali tespit algoritmaları (Spoofing, Iceberg, OBI)
  - `src/ui.rs` — Ratatui tabanlı çift panelli terminal arayüzü

> **💡 Bu Faz Ne İşe Yarar?**
> Uygulamanın iskeletini ve asenkron altyısını kurar. Veri çekme (ağ), veri işleme (emir defteri ve anomali tespiti) ve ekran çizimi (TUI) birbirini kilitlemeden (non-blocking) ayrı iş parçacıklarında (async task) çalışabilsin diye temel mimariyi hazırlar.
>
> **🚀 Bunu Yaparsak Ne İşe Yarayacak?**
> Proje derlenebilir (`cargo check` / `cargo run`) hale gelecek. Ağdan saniyede yüzlerce mesaj gelirken arayüzün donmamasını sağlayan `tokio::sync::mpsc` kanal yapısı hazır olacak.
>
> **⏭️ Sonrasında Ne Yapmalıyız?**
> İskelet hazır olduktan sonra **Faz 2**'ye geçip borsadan canlı veriyi (WebSocket + REST Snapshot) içeri akıtmaya başlamalıyız.

---

## 🌐 Faz 2: Borsa Veri Akışı Katmanı (Sıfır API Anahtarı)
- [x] **2.1. WebSocket Bağlantı Yöneticisi (`network.rs`):**
  - Binance Public WebSocket uç noktasına (`wss://stream.binance.com:9443/stream`) API anahtarı gerektirmeden bağlanma.
  - `<symbol>@depth@100ms` (100ms L2 emir defteri delta güncellemeleri) akışına abone olma.
  - `<symbol>@aggTrade` (Gerçekleşen anlık alım/satım işlemleri — Iceberg ve Spoof doluluk oranı tespiti için) akışına abone olma.
- [x] **2.2. L2 Emir Defteri Senkronizasyonu:**
  - İlk bağlantıda REST API üzerinden başlangıç derinlik tablosunu (Snapshot) çekme ve `updateId` ile WebSocket delta paketlerini senkronize etme.
- [x] **2.3. Bağlantı Dayanıklılığı ve Dinamik Akış Değişimi:**
  - Kopma durumunda otomatik yeniden bağlanma (auto-reconnect) ve Ping/Pong yönetimi.
  - Kullanıcı `[s]` tuşuyla işlem çiftini değiştirdiğinde mevcut akışı kapatıp yeni pariteye geçiş yapma.

> **💡 Bu Faz Ne İşe Yarar?**
> Uygulamanın borsadaki "gözü ve kulağıdır". WebSocket sadece *değişen* kademeleri (delta) gönderdiği için önce REST ile tam fotoğrafı (Snapshot) çeker, ardından her `100ms`'de bir gelen emir değişimlerini ve gerçekleşen işlemleri (`aggTrade`) gerçek zamanlı yakalar.
>
> **🚀 Bunu Yaparsak Ne İşe Yarayacak?**
> Herhangi bir üyelik veya API anahtarı olmadan doğrudan borsanın ham L2 veri akışını kendi bilgisayarımıza milisaniyeler içinde çekebileceğiz. Ayrıca hem bekleyen emirleri (`depth`) hem de gerçekleşen işlemleri (`aggTrade`) aynı anda bildiğimiz için **"Bu büyük emir gerçekten satıldı mı yoksa balina tarafından sahte olarak iptal mi edildi?"** sorusunu yanıtlayabileceğiz.
>
> **⏭️ Sonrasında Ne Yapmalıyız?**
> Ham veriyi borsadan başarıyla çektiğimizde **Faz 3**'e geçerek bu verileri bellekte canlı bir Emir Defteri (`BTreeMap`) tablosuna dönüştürmeliyiz.

---

## 📊 Faz 3: Yerel L2 Emir Defteri ve OBI Motoru
- [x] **3.1. Yüksek Performanslı Emir Defteri (`orderbook.rs`):**
  - `BTreeMap` tabanlı sıralı Alış (`Bids`) ve Satış (`Asks`) fiyat kademelerini bellekte tutma.
  - Gelen `100ms` delta paketlerinde miktar `0.0` ise fiyat kademesini silme, değilse miktarı güncelleme.
- [x] **3.2. Temel Piyasa Metrikleri:**
  - En iyi $N$ alış ve satış kademesini (Top Bids/Asks) listeleme.
  - Anlık **Makas (Spread)** hesaplaması ($\text{En İyi Ask} - \text{En İyi Bid}$).
  - Kademelerdeki emir büyüklüklerini dolar bazında ($\text{Fiyat} \times \text{Miktar}$) hesaplayıp balina duvarlarını (`⚠️`) işaretleme.
- [x] **3.3. Emir Defteri Dengesizliği (OBI) Hesaplaması:**
  - İlk $N$ kademedeki alış ve satış hacmine göre gerçek zamanlı oran hesaplama:
    $$\text{OBI} = \frac{V_{\text{bid}} - V_{\text{ask}}}{V_{\text{bid}} + V_{\text{ask}}}$$
  - OBI skoruna göre piyasa yönü etiketi üretme (`YÜKSELİŞ`, `DÜŞÜŞ`, `NÖTR`).

> **💡 Bu Faz Ne İşe Yarar?**
> Borsadan gelen ham sayısal güncellemeleri anlamlı ve sıralı bir fiyat/miktar tablosuna dönüştürür. Hangi fiyatta ne kadar BTC alıcı/satıcı bekliyor ve şu an tahtada alıcılar mı yoksa satıcılar mı baskın (OBI) bunu milisaniyelik olarak hesaplar.
>
> **🚀 Bunu Yaparsak Ne İşe Yarayacak?**
> Sol paneldeki **Canlı L2 Emir Defteri** verisi tamamen hazır hale gelecek. Hangi kademede devasa bir duvar (`⚠️`) olduğunu ve anlık OBI oranını (örn. `-0.64 DÜŞÜŞ`) gerçek zamanlı görebileceğiz.
>
> **⏭️ Sonrasında Ne Yapmalıyız?**
> Artık elimizde canlı emir defteri ve gerçekleşen işlemler olduğuna göre **Faz 4**'e geçip bu defter üzerindeki hileleri ve balina manipülasyonlarını yakalayan **IDS Dedektör Motorunu** yazmalıyız.

---

## 🚨 Faz 4: Manipülasyon ve Anomali Tespit Motoru (IDS)
- [x] **4.1. 👻 Balina Spoofing (Sahte Duvar) Tespiti (`detector.rs`):**
  - Belirlenen filtre eşiğini (örn. `$500k`) aşan devasa limit emirleri zaman damgası ve başlangıç miktarıyla izlemeye alma (`TrackedWall`).
  - İzlenen duvarın ne kadarının gerçek işlemle (`aggTrade`) dolduğunu (`Fill rate %`) takip etme.
  - Emir çok kısa sürede (örn. `< 1000ms`) ve düşük doluluk oranıyla (`Fill rate < %5`) iptal edilirse/çekilirse:
    - `👻 SPOOF TESPİT EDİLDİ (ASK / BID)`
    - Detay satırı: `└─ 142.5 BTC ($9.7M) 320ms'de çekildi | Doluluk: 0.0% -> Yükseliş/Düşüş Tuzağı!`
- [x] **4.2. 🧊 Buzdağı (Iceberg) Emir Tespiti:**
  - Bir fiyat kademesindeki görünür emir miktarını (`Görünür`) kaydederken, aynı fiyat seviyesinde gerçekleşen toplam işlem hacmini (`Gerçekleşen`) izleme.
  - Gerçekleşen işlem hacmi, görünür derinliği belirli bir çarpanın üzerinde aşarsa ve kademe tükenmiyorsa:
    - `🧊 ICEBERG TESPİT EDİLDİ (BID / ASK)`
    - Detay satırı: `└─ Görünür: 2.1 BTC | Gerçekleşen: 38.4 BTC | Gizli alıcı satış baskısını emiyor.`
- [x] **4.3. ⚖️ OBI Kayması (Ani Baskı Değişimi) Tespiti:**
  - Kısa zaman penceresinde OBI değerinin sert yön değiştirmesini (örn. `+0.50`'den `-0.60`'a geçiş) mikro trend dönüş sinyali olarak IDS günlüğüne kaydetme.

> **💡 Bu Faz Ne İşe Yarar?**
> **SpoofHound'un beynidir.** İnsan gözünün `100ms` hızında yakalayamayacağı manipülasyonları matematiksel olarak yakalar:
> 1. **Spoofing:** Balina tahtaya 145 BTC satış duvarı koyup herkesi korkutarak sattırır, fiyat duvara değmeden 320ms içinde duvarı iptal eder (`Doluluk: %0.0`). Bu faz o duvarın gerçek bir satış değil, sahte bir tuzak olduğunu kanıtlar.
> 2. **Iceberg:** Tahtada sadece `2.1 BTC` alıcı görünürken o fiyattan `38.4 BTC` satış yapılmasına rağmen fiyat düşmüyorsa, orada gizli bir kurumsal alıcı (Iceberg) vardır. Bu faz bunu açığa çıkarır.
>
> **🚀 Bunu Yaparsak Ne İşe Yarayacak?**
> Sağ paneldeki **Manipülasyon & Anomali Radarı (IDS Kaydı)** canlı alarmlar üretmeye başlayacak. Mum grafiğine bakanların göremediği gizli alıcıları ve sahte duvarları anında yakalayabileceğiz.
>
> **⏭️ Sonrasında Ne Yapmalıyız?**
> Tespit motoru alarmları ürettiğine göre **Faz 5**'e geçip tüm bu verileri [README.md](file:///c:/Users/efe/Desktop/spoofhound/spoofhound/README.md) içindeki şık terminal arayüzüne (TUI) bağlamalıyız.

---

## 🖥️ Faz 5: Terminal Arayüzü (Ratatui TUI) ve Kontroller
- [x] **5.1. Ana Düzen (Layout) Tasarımı (`ui.rs`):**
  - **Üst Çubuk (Header):** `SpoofHound v0.1.0`, `[ Sembol: BTCUSDT ]`, `[ Akış: 100ms ]`, `[ OBI: -0.64 (DÜŞÜŞ) ]`.
  - **Sol Panel — `📊 CANLI L2 EMİR DEFTERİ (En İyi Alış/Satış)`:**
    - Ask kademeleri (Kırmızı), hacim doluluk barları (`████░░░░░░`), BTC miktarı ve balina duvarı uyarısı (`⚠️`).
    - Orta ayırıcı: `─────────────── MAKAS: $0.50 ─────────────`.
    - Bid kademeleri (Yeşil), hacim doluluk barları ve miktarlar.
  - **Sağ Panel — `🚨 MANİPÜLASYON & ANOMALİ RADARI (IDS Kaydı)`:**
    - Zaman damgalı, renklendirilmiş canlı anomali akışı (`[01:02:11.402]`).
  - **Alt Çubuk (Footer):**
    - `├─ [q] Çıkış ── [s] Çift Değiştir ── [f] Filtre Eşiği ($500k) ── [c] Kayıtları Temizle ─┤`
- [x] **5.2. Klavye Etkileşimleri:**
  - `q` / `Esc`: Uygulamadan güvenli çıkış ve terminal ekranını eski haline döndürme.
  - `s`: Popüler pariteler arasında geçiş (`BTCUSDT` → `ETHUSDT` → `SOLUSDT` → `BNBUSDT`) veya sembol giriş penceresi.
  - `f`: Balina filtre eşiğini değiştirme (`$100k` → `$250k` → `$500k` → `$1M` → `$5M`).
  - `c`: Sağ paneldeki IDS anomali kayıtlarını temizleme.

> **💡 Bu Faz Ne İşe Yarar?**
> Arka planda akan binlerce veriyi ve IDS alarmlarını terminal ekranında gerçek zamanlı, renkli, okunabilir ve klavye ile yönetilebilir bir kontrol paneline dönüştürür.
>
> **🚀 Bunu Yaparsak Ne İşe Yarayacak?**
> Uygulamayı çalıştırdığımızda tıpkı bir siber güvenlik radar ekranı gibi sol tarafta canlı derinlik barlarını, sağ tarafta ise yakalanan balina hareketlerini anlık olarak izleyebileceğiz ve tek tuşla parite veya dolar eşiği değiştirebileceğiz.
>
> **⏭️ Sonrasında Ne Yapmalıyız?**
> Arayüz ve tüm fonksiyonlar birleştikten sonra **Faz 6**'ya geçerek sahte verilerle algoritmalarımızı test etmeli ve performans ince ayarı yapmalıyız.

---

## 🧪 Faz 6: Test, Simülasyon ve Optimizasyon
- [x] **6.1. Birim ve Senaryo Testleri:**
  - Sahte duvar (Spoof) ve gizli emir (Iceberg) algoritmalarını doğrulamak için sentetik emir defteri olaylarıyla `cargo test` senaryoları yazma.
- [x] **6.2. Bellek ve Render Performansı:**
  - IDS kayıt listesini sabit boyutlu bir `VecDeque` (örn. son 200 kayıt) içinde tutarak bellek sızıntısını önleme.
  - TUI ekran yenileme hızını (örn. 30-60 FPS) ağ akışından bağımsız ve akıcı tutma.

> **💡 Bu Faz Ne İşe Yarar?**
> Borsada her saniye balina spoofing olmayabilir; yazdığımız tespit algoritmalarının kesinlikle doğru çalıştığından emin olmak için yapay balina saldırısı senaryoları üretip sistemi test etmemizi ve uzun süreli çalışmalarda RAM şişmesini önlememizi sağlar.
>
> **🚀 Bunu Yaparsak Ne İşe Yarayacak?**
> Sistem saatlerce açık kalsa bile bellek tüketimi sabit kalacak ve yüksek volatilite anlarında (FED kararları, ani çöküşler) bile sıfır takılma ile çalışacak.

---

# 📌 Durum Özeti & Rehber: Ne Yapıldı, Ne İşe Yarar ve Sırada Ne Var?

### ✅ 1. Şu Ana Kadar Ne Yapıldı ve Ne İşe Yarar?
1. **[README.md](file:///c:/Users/efe/Desktop/spoofhound/spoofhound/README.md) ve [todo.md](file:///c:/Users/efe/Desktop/spoofhound/spoofhound/todo.md) Oluşturuldu (PR #1):**
   - **Ne İşe Yarar?** Projenin vizyonunu, çözdüğü problemi (L2 Emir Defteri manipülasyonları) ve 6 fazlık geliştirme yol haritasını netleştirdi.
2. **Faz 1 — Çekirdek Mimari Kuruldu (PR #2):**
   - **Ne İşe Yarar?** `Cargo.toml` bağımlılıklarını ve `config`, `network`, `orderbook`, `detector`, `ui` modül yapılarını oluşturdu.
3. **Faz 2 — Borsa Veri Akışı Katmanı Tamamlandı (`src/network.rs` — PR #3):**
   - **Ne İşe Yarar?** Sıfır API anahtarı ile Binance birleşik WebSocket akışına (`<symbol>@depth@100ms` + `<symbol>@aggTrade`) bağlanır, başlangıçta REST Snapshot çekip `lastUpdateId` ile delta paketlerini kayıpsız senkronize eder, kopmalarda otomatik yeniden bağlanır (exponential backoff + yedek endpoint) ve `[s]` tuşuyla anlık parite değişimini destekler.
4. **Faz 3 — Yerel L2 Emir Defteri ve OBI Motoru Tamamlandı (`src/orderbook.rs` — PR #4):**
   - **Ne İşe Yarar?** `BTreeMap` tabanlı sıralı Alış/Satış kademelerini tutar, `100ms` delta güncellemelerini sıra numarası kontrolüyle uygular, değişen kademeleri (`LevelChange`) IDS dedektörü için raporlar, en iyi alış/satış kademelerini balina duvarı (`⚠️`) işaretiyle listeler, anlık Makas (`Spread`) ve **OBI (`[-1.0, +1.0]`)** piyasa yönünü (`YÜKSELİŞ`, `DÜŞÜŞ`, `NÖTR`) hesaplar.
5. **Faz 4 — Manipülasyon ve Anomali Tespit Motoru Tamamlandı (`src/detector.rs` — PR #5):**
   - **Ne İşe Yarar?** Emir defterindeki kademe değişimlerini (`LevelChange`) ve gerçekleşen işlemleri (`aggTrade`) birleştirerek **👻 Balina Spoofing (Sahte Duvar)**, **🧊 Buzdağı (Iceberg) Gizli Emir** ve **⚖️ Ani OBI Kayması** anomalilerini gerçek zamanlı tespit eder.
6. **Faz 5 & Faz 6 — Ratatui TUI Arayüzü, Kontroller ve Simülasyon Testleri Tamamlandı (`src/ui.rs`, `src/main.rs` — PR #6):**
   - **Ne İşe Yarar?** Çift panelli terminal arayüzünü (`📊 CANLI L2 EMİR DEFTERİ` ve `🚨 MANİPÜLASYON & ANOMALİ RADARI`), hacim çubuklarını (`████░░░░░░`), `MAKAS` göstergesini, klavye kısayollarını (`[q]`, `[s]`, `[f]`, `[c]`) ve 20 kapsamlı birim/simülasyon testini birleştirir.

---

### 🔍 2. Hangi Modülü Yaparsak Bize Ne Kazandıracak? (Özet Tablo)

| Modül / Adım | Yapıldığında Ne İşe Yarayacak? | Yapılmazsa Ne Eksik Kalır? |
| :--- | :--- | :--- |
| **`network.rs` (`@depth@100ms` + `@aggTrade`)** ✅ | Borsadaki emir değişimlerini ve gerçekleşen işlemleri 100ms hızında bedava (API anahtarsız) çeker. | Veri gelmez veya sadece emir defteri çekilirse (`aggTrade` olmadan) bir emrin **iptal mi edildiği yoksa gerçekten satıldığı mı** ayırt edilemez. |
| **`orderbook.rs` (L2 Defter + OBI)** ✅ | Alış/Satış kademelerini sıralar, makası (Spread) ve anlık baskı yönünü (`OBI`) hesaplar. | Fiyat kademeleri karışır, hangi fiyatta duvar olduğu ve piyasanın düşüş/yükseliş baskısı bilinemez. |
| **`detector.rs` (Spoof & Iceberg IDS)** ✅ | Sahte duvar çeken balinaları (`👻 SPOOF`) ve gizli kurumsal alıcıları (`🧊 ICEBERG`) gerçek zamanlı yakalar. | Uygulama sıradan bir emir defteri görüntüleyicisi olarak kalır; manipülasyon tespiti yapamaz. |
| **`ui.rs` & `main.rs` (Ratatui TUI)** ✅ | Verileri hacim barları (`████░░`), uyarı ikonları (`⚠️`) ve canlı IDS loglarıyla terminalde görselleştirir. | Veriler sadece okunması zor ham konsol yazıları (`println!`) olarak akar, kullanılamaz. |

---

### 🧭 3. Şimdi Sonrasında Ne Yapmalıyız? (Sıradaki Adım)

Tüm fazlar (Faz 1 – Faz 6) başarıyla tamamlandı! `cargo run --release` komutu ile canlı terminal arayüzü doğrudan çalıştırılabilir.

---

### 🔀 4. Pull Request (PR) ve Çakışmasız (Conflict-Free) Merge Stratejisi

Geliştirme sürecinde hiçbir dosya çakışması (merge conflict) yaşanmaması için her faz sıralı ve izole branch'ler halinde ilerler:

| PR Sırası | Branch Adı | Kapsadığı Dosyalar | Çakışma Önleme Kuralı |
| :--- | :--- | :--- | :--- |
| **PR #1** ✅ | `docs/todo-roadmap` | `README.md`, `todo.md` | Sadece dokümantasyon ve yol haritasını içerir; kod dosyalarına dokunmaz. |
| **PR #2** ✅ | `feat/phase1-core-setup` | `Cargo.toml`, `src/main.rs`, `src/config.rs` | `PR #1` `main` dalına merge edildikten sonra güncel `main` üzerinden açılır. |
| **PR #3** ✅ | `feat/phase2-network-ws` | `src/network.rs`, `todo.md` | Sadece WebSocket ve REST veri çekme katmanını kodlar. |
| **PR #4** ✅ | `feat/phase3-orderbook-obi` | `src/orderbook.rs`, `todo.md` | Sadece yerel L2 Emir Defteri ve OBI matematik motorunu kodlar. |
| **PR #5** ✅ | `feat/phase4-ids-detector` | `src/detector.rs`, `todo.md` | Sadece Spoofing ve Iceberg tespit algoritmalarını içerir. |
| **PR #6** 🚀 | `feat/phase5-ratatui-tui` | `src/ui.rs`, `src/main.rs`, `todo.md` | Tüm modülleri terminal arayüzünde (TUI) birleştirir ve klavye kısayollarını bağlar. |

> **🛡️ Altın Kural (Sıfır Çakışma):**
> Yeni bir faza geçmeden önce her zaman `git checkout main && git pull origin main` çalıştırılır ve yeni branch güncel `main` üzerinden (`git checkout -b <yeni-branch>`) açılır. Böylece branch'ler arasında asla çakışma (conflict) oluşmaz.
