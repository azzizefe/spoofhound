# 🏛️ Billions (Axe Capital & Taylor Mason) Stratejileri ve SpoofHound Entegrasyonu
> **"What's the point of having 'fuck you' money if you never say 'fuck you'?" — Bobby Axelrod**  
> *Wall Street'in En Agresif Hedge Fon Taktiklerini Sıfır Gecikmeli Kripto Mikro-Yapısına Uyarlama Rehberi*

---

## 1. Giriş: Billions Dizisinin Arkasındaki Gerçek Wall Street Felsefesi

Showtime'ın kült dizisi **Billions**, milyarder hedge fon yöneticisi **Bobby Axelrod (Axe Capital)** ile dahi quant analisti **Taylor Mason**'ın acımasız finans savaşlarını konu alır. Bu dizideki işlemler kurgu değil; **SAC Capital (Steve Cohen)**, **Tudor Investment (Paul Tudor Jones)** ve modern HFT fonlarının gerçek taktiklerinden esinlenmiştir.

Axe Capital'ın iki temel omurgası vardır:
1. **Bobby Axelrod (İçgüdü, Asimetrik Güç ve Rakibi Boğma):** Karşı tarafın (retail ve zayıf fonların) nerede köşeye sıkıştığını hissetmek, onların zorunlu tasfiyelerini (margin call) tetiklemek ve tahtayı kilitlemek (*cornering the market*).
2. **Taylor Mason (Saf Mantık, Duygusuz Quant Matematiği ve Likidite Profili):** İnsan psikolojisini denklemden çıkarıp tahtadaki likidite kuraklığını (*liquidity drought*), emir akışı dengesizliklerini ve mikro-arbitrajları saniyesinde matematiğe dökmek.

---

## 2. Dizideki Efsanevi Taktikler ve Piyasa Karşılıkları

```
┌────────────────────────────────────────────────────────────────────────┐
│                        AXE CAPITAL OYUN PLANI                          │
├───────────────────────────┬────────────────────────────────────────────┤
│ Bobby Axelrod Taktikleri  │ 🎯 Squeeze, Stop Hunt, Cornering, Spoof    │
├───────────────────────────┼────────────────────────────────────────────┤
│ Taylor Mason Taktikleri   │ 📐 Microstructure Vacuum, Asymmetric Risk  │
└───────────────────────────┴────────────────────────────────────────────┘
```

### 1. The Short Squeeze & Cornering (Tahtayı Kilitleme Operasyonu)
* **Dizideki Olay:** Axelrod, bir hissede aşırı miktarda açığa satış (short) olduğunu gördüğünde, piyasadaki tüm ödünç alınabilir hisseleri ve limit satışları toplar. Fiyatı yukarı sürerek short açanları zorunlu tasfiyeye sürükler ve onları iflas ettirir.
* **Kriptodaki Karşılığı:** Bir altcoinde Open Interest (Açık Pozisyon) tavan yapmışken ve fonlama oranı aşırı negatifken (`Negative Funding`), balinaların tahtadaki tüm satış kademelerini bir anda süpürüp (Market Sweeps) kaldıraçlı satıcıları tasfiye etmesi.

### 2. The Bear Raid (Ayı Baskını & Panik Tetikleme)
* **Dizideki Olay:** Karşı tarafın zayıf olduğu ve destek seviyesinin altında çok fazla stop-loss olduğu anı kollar. Aniden büyük bir piyasa satışı başlatarak stopları tetikler; tetiklenen stoplar peş peşe satış getirir (kaskad) ve en dipten tüm malı geri toplar.
* **Kriptodaki Karşılığı:** Tahtadaki zayıf alış kademelerini tek bir agresif piyasa satışı ile delip geçmek (`MarketSweepEvent`), CVD'yi dibe vurdurmak ve panik bittiğinde Iceberg emriyle tahtayı emmek.

### 3. Taylor Mason: "Liquidity Drought" (Likidite Kuraklığı & Boşluk)
* **Dizideki Olay:** Taylor Mason, bir hissenin derinliğinin belirli bir zaman diliminde (örneğin seans geçişlerinde) kuruduğunu fark eder. Bu kurulukta normalde 10 milyon dolarla oynatılamayacak fiyatın, sadece 500 bin dolarla %5 fırlatılabileceğini hesaplar.
* **Kriptodaki Karşılığı:** Gece saatlerinde veya seans kapanışlarında derinlik tablosunda alış/satış hacminin çekildiği anı yakalamak (**Liquidity Vacuum**).

---

## 3. Bu Stratejileri SpoofHound'a Nasıl Ekleriz? ("Axe Protocol")

Mevcut çalışan v0.3.0 sistemimizin performansını 1 nanosaniye bile etkilemeden, bağımsız bir **`src/alpha/axe.rs`** modülü olarak entegre edilebilir 3 büyük silah:

---

### 🗡️ Silah 1: Axelrod Squeeze Radar (Likidite Kilitleme & Short Boğma)
* **Algoritma Mantığı:**
  - Tahtadaki ilk 20 kademedeki toplam satış likiditesi (`Total Ask Depth`) ile son 1 dakikadaki ortalama piyasa alış hacmi kıyaslanır.
  - Eğer tahtadaki satış duvarı anormal derecede incelmişse ve CVD agresif şekilde yukarı kırılıyorsa:
  - 👉 **Axe Alert:** `🔥 AXE SQUEEZE DETECTED: Asks are bone dry! Aggressive buys will cause +4% explosive spike. JOIN THE PUMP!`

```rust
// Sözde Kod (src/alpha/axe.rs)
pub struct AxeSqueezeDetector {
    pub ask_thinness_threshold: f64,
    pub aggressive_buy_burst_usd: f64,
}

impl AxeSqueezeDetector {
    pub fn evaluate(&self, depth: &OrderBookDepth, recent_buy_volume_usd: f64) -> Option<AxeAlert> {
        let total_top5_ask_depth_usd = depth.top_asks_volume_usd(5);
        if recent_buy_volume_usd > total_top5_ask_depth_usd * 2.5 {
            return Some(AxeAlert::ShortSqueezeImminent);
        }
        None
    }
}
```

---

### 🗡️ Silah 2: Bear Raid Early Warning (Ayı Tuzağı & Dibi Süpürme)
* **Algoritma Mantığı:**
  - Tahtanın hemen altındaki alış emirleri incelenir.
  - Eğer 1-2 saniye içinde ardışık 3 seviye süpürülmüşse (`MarketSweepEvent (Sell)`),
  - Ama hemen ardından fiyatta yeni bir dip gelmeyip büyük bir gizli limit alış (`Iceberg Order`) girmişse:
  - 👉 **Axe Alert:** `🩸 BEAR RAID COMPLETED: Retail panic sellers were absorbed by a whale. V-SHAPE RECOVERY IMMINENT!`

---

### 🗡️ Silah 3: Taylor Mason "Asymmetric Risk/Reward Matrix"
* **Algoritma Mantığı:**
  - Taylor Mason asla 1'e 1 işlem yapmaz; risk 1 birimken kazanç potansiyeli en az 3.5 - 4 birim olmalıdır.
  - SpoofHound en yakın **Likidite Kalesi (Liquidity Fortress - Destek)** ile en yakın **Büyük Satış Duvarı (Direnç)** arasındaki mesafeyi ölçer:
    $$\text{Axe R:R} = \frac{\text{Distance to Resistance Wall}}{\text{Distance to Support Fortress}}$$
  - Eğer $\text{Axe R:R} \ge 3.5$ ise ve tahtada sahte spoof duvarı yoksa:
  - 👉 **Axe Alert:** `📐 TAYLOR MASON ASYMMETRIC ENTRY: R:R = 1:4.2 | Stop: $99.80 | Target: $104.20`

---

## 4. TUI Arayüzüne Entegrasyon: `[x]` (Axe Capital Mode)

Kullanıcı terminalde **`[x]`** tuşuna bastığında, ekranın üst köşesinde Axe Capital tarzı minimalist ve sert bir istihbarat kutusu belirir:

```text
┌─── [x] AXE CAPITAL INTELLIGENCE RADAR ──────────────────────────────────────┐
│ PREDATOR SIGNAL : 🔥 SHORT SQUEEZE CORNERING IN PROGRESS                     │
│ TAHTA DURUMU    : Asks kurudu (Satıcı derinliği %82 eridi)                   │
│ ORDER FLOW      : +4.2M$ Agresif Alış | Satış Duvarı: $420K (6 kat fark!)   │
│ RAKİP DURUMU    : Ayılar köşeye sıkıştı, zorunlu tasfiyeler tetikleniyor     │
│ AXE EMİR ÖNERİSİ: PİYASADAN AL (Market Buy) | Stop: -0.4% | Hedef: +3.2%    │
│ MOTTO           : "When someone tries to hurt you, you destroy them."        │
└─────────────────────────────────────────────────────────────────────────────┘
```

---

## 5. Sistemi Bozmadan Adım Adım Kodlama Planı

1. **`src/alpha/mod.rs` ve `src/alpha/axe.rs` Oluşturulması:**
   - Mevcut ağ koduna veya emir defterine dokunulmaz.
   - Sadece `MarketSweepEvent` ve `OrderBookSnapshot` üzerinden istatistik üreten saf bir matematik motoru olur.
2. **Sıfır Bellek Tahsisi (Zero-Allocation):**
   - Axe Capital metrikleri `RingBuffer` üzerinde çalışır, bellek sızıntısı yapmaz.
3. **Klavye Kısayolu `[x]`:**
   - `ui.rs` içine `show_axe_modal: bool` eklenir, mevcut pencereleri etkilemez.
4. **Birim Testleri (`cargo test`):**
   - Axe Squeeze ve Bear Raid senaryoları simüle edilerek test edilir.

