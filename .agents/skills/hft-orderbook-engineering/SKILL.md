---
name: hft-orderbook-engineering
description: >-
  15 yıllık kıdemli sistem mimarı ve 10 yıllık HFT/Kripto Rust geliştiricisi kılavuzu.
  L2/L3 emir defteri (orderbook) mühendisliği, mikrosaniyelik düşük gecikme (low-latency),
  sıfır tahsisat (zero-allocation), OBI, CVD, piyasa mikro-yapısı (market microstructure)
  ve misyon-kritik ticaret sistemleri standartlarını uygular.
---

# ⚡ HFT Orderbook Engineering & High-Performance Rust Trading Systems

Bu beceri dokümanı (`SKILL.md`), 15 yıllık yazılım mimarlığı ve 10 yılı aşkın profesyonel Rust HFT (High-Frequency Trading) ve algoritmik piyasa yapıcılık (Market Making) tecrübesinin damıtılmış kurallarını içerir.

`SpoofHound` ve benzeri misyon-kritik, düşük gecikmeli finansal sistemlerde geliştirme yaparken bu dokümandaki ilkelere harfiyen uyulur.

---

## 🏛️ 1. Temel Felsefe & Sistem Mimarisi

Finansal piyasalarda **gecikme (latency)** doğrudan kâr/zarardır. Ancak hız, **doğruluk ve determinizmden** ödün verilerek elde edilemez.

### Üç Altın Kural:
1. **Veri Yolu (Hot Path) ve Kontrol Yolu (Cold Path) Kesinlikle Ayrılmalıdır:**
   - **Hot Path:** WebSocket soketinden bayt okuma, JSON/Binary deserialization, L2 BTreeMap güncelleme, OBI ve anomali filtreleme. Burada disk I/O, senkron kilit (mutex contention), dinamik bellek tahsisi (heap allocation) veya console logging **kesinlikle yasaktır**.
   - **Cold Path:** TUI ekran çizimi (30-60 FPS), CSV/JSONL diske yazma, kullanıcı klavye girdileri. Hot path'i asla bloklamayacak şekilde `tokio::sync::mpsc` ring buffer'ları ile izole edilir.
2. **Panic-Free & Fail-Fast Operasyon:**
   - Canlı finansal sistemde `unwrap()`, `expect()`, kontrolsüz `panic!` kabul edilemez.
   - Her hata `Result<T, E>` veya graceful fallback ile karşılanmalı, borsa bağlantı kopmalarında Exponential Backoff ile otomatik iyileşme (Self-Healing) sağlanmalıdır.
3. **Milisaniye Değil, Mikrosaniye ve Determinizm:**
   - `Event-to-Action` gecikmesi (borsanın borsada eşleştiği an $\to$ ağ transferi $\to$ soket okuma $\to$ modelleme $\to$ karar) her zaman ölçülmeli ve p50 / p95 / p99 metrikleri şeffaf tutulmalıdır.

---

## 🦀 2. Rust Low-Latency Kodlama Standartları

### A. Sıfır Tahsisat (Zero-Allocation) & Veri Yerelliği (Data Locality)
- **Heap Allocation Kaçınması:** Sıcak döngülerde (`while let Some(msg) = ws.next()`) her mesaj için yeni `String`, `Vec` veya `format!()` üretilmemelidir.
- **OrderedPrice Optimizasyonu:** `f64` doğrudan `Eq` / `Ord` uygulanamaz. Fiyatlar ya sabit noktalı tam sayı (Fixed-point integer, örn: nano-units / `i64`) olarak saklanmalı ya da `OrderedPrice` gibi `u64` bit temsilli hafif sarıcılarla karşılaştırılmalıdır.
- **Ring Buffer ve Bounded Channels:** Sınırsız büyüyen `Vec` bellek sızıntısına ve GC benzeri bellek temizleme duraklamalarına yol açar. Her kuyruk (`mpsc::channel(10_000)`) sınırlı olmalı, dolma durumunda eskiyi düşüren veya backpressure uygulayan mantık işletilmelidir.

### B. Eşzamanlılık (Concurrency) & Kilitlenme Karşıtlığı
- Paylaşılan durumlarda (`Arc<RwLock<OrderBook>>`) yazma kilitleri (write locks) **mikrosaniyeden kısa** tutulmalıdır.
- Mümkün olan yerlerde **Actor Modeli** veya **Single-Writer MPMC Pipeline** tercih edilmelidir:
  - Tek iş parçacığı emir defterini yazar (sıfır kilit).
  - TUI veya Kaydedici periyodik olarak defterin kopyasını veya delta olaylarını tüketir.

---

## 📈 3. Kuant & Piyasa Mikro-Yapısı (Market Microstructure) Formülasyonları

### 1. Emir Defteri Dengesizliği (Order Book Imbalance - OBI)
OBI, ilk $N$ kademedeki alış (`Bid`) ve satış (`Ask`) hacim ağırlıklarının normalize farkıdır:

$$\text{OBI} = \frac{\sum_{i=1}^{N} V_{\text{bid}, i} - \sum_{i=1}^{N} V_{\text{ask}, i}}{\sum_{i=1}^{N} V_{\text{bid}, i} + \sum_{i=1}^{N} V_{\text{ask}, i}} \quad \in [-1.0, +1.0]$$

- $\text{OBI} \ge +0.35$: Güçlü Alıcı Baskısı (Bullish Imbalance)
- $\text{OBI} \le -0.35$: Güçlü Satıcı Baskısı (Bearish Imbalance)
- $\Delta\text{OBI} \ge 0.70$ (kısa pencerede): Ani Mikro-Trend Dönüşü (Flash Pressure Shift)

### 2. Kümülatif Hacim Deltası (Cumulative Volume Delta - CVD)
Bekleyen emirler (pasif likidite) her an iptal edilebilir (spoofing). Piyasa emriyle tahtaya vuran agresif işlemler (aggressor flow) ise gerçektir:

$$\Delta V = \begin{cases} +V_{\text{trade}} & \text{eğer işlem agresif alıcı ise (is\_buyer\_maker == false)} \\ -V_{\text{trade}} & \text{eğer işlem agresif satıcı ise (is\_buyer\_maker == true)} \end{cases}$$

$$\text{CVD}_t = \text{CVD}_{t-1} + \Delta V$$

- **CVD Divergence (Uyuşmazlık):** Fiyat düşerken veya yatayken CVD hızla yükseliyorsa, pasif satış duvarlarının arkasında kurumsal alıcıların agresifçe mal topladığı (Absorption) kanıtlanır.

### 3. Balina Spoofing Tespiti
Bir emrin manipülasyon (spoofing) sayılması için 3 koşul aynı anda sağlanmalıdır:
1. $V_{\text{order}} \ge \text{Whale Threshold}$ (Hedef USD Büyüklüğü, örn. $\ge \$100,000$ veya tahta medyanının $4\times$ katı).
2. $T_{\text{lifetime}} \le 5000\text{ ms}$ (Kısa sürede tahtadan çekilme).
3. $\text{Fill Rate} = \frac{V_{\text{executed}}}{V_{\text{initial}}} \le \%5.0$ (İşlem görmeden, piyasayı korkutup kaçırma amaçlı iptal).

### 4. Buzdağı (Iceberg) Tespiti
Görünen kademe derinliği $V_{\text{depth}}$ tükenmeden, o fiyatta gerçekleşen işlem hacmi $V_{\text{executed}} \ge 3 \times V_{\text{depth}}$ seviyesine ulaşıyorsa orada gizli kurumsal bir reload emri çalışmaktadır.

---

## 🛠️ 4. Operasyonel Titizlik (Operational Rigor) & Geliştirici Kontrol Listesi

Yeni bir özellik veya kod bloğu eklenirken aşağıdaki 6 soruya "EVET" denmelidir:
- [ ] **Mevcut API ve TUI bozuldu mu?** Geriye dönük uyumluluk korunmalı, var olan klavye kısayolları ve formatlar korunmalıdır.
- [ ] **Hot path üzerinde I/O yapıldı mı?** `println!`, `eprintln!`, dosya yazma sıcak yolda olmamalıdır.
- [ ] **CPU tüketimi makul mü?** Terminal çizimi `tokio::time::interval(33ms)` (~30 FPS) ile sınırlanmalı, gereksiz busy-wait yapılmamalıdır.
- [ ] **Birim ve simülasyon testleri yazıldı mı?** Sahte WebSocket paketleriyle edge-case'ler test edilmelidir.
- [ ] **Hata durumlarında sistem hayatta kalıyor mu?** Ağ koptuğunda, borsadan geçersiz JSON geldiğinde veya sayısal taşmalarda (`NaN`, `Inf`) sistem panic üretmeden toparlanmalıdır.
- [ ] **Dokümantasyon güncel mi?** Kod içi Rustdoc açıklamaları ve `todo.md` PR takip tablosu eksiksiz güncellenmelidir.

