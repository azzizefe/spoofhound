# 🚀 OTONOM 2X BİLEŞİK KASA TARAYICISI (AUTONOMOUS 2X COMPOUNDING SCANNER)
## 60 Günde 100$'ı 200$'a Katlayan Çoklu Parite Tarama ve Fırsat Sıralama Sistemi

> **Misyon:** 100$ bütçe ile başlayıp her 60 günde bir kasayı $2\times$ bileşik büyüterek (100$ ➔ 200$ ➔ 400$ ➔ 800$...) sürdürülebilir sermaye katlama hedefine ulaşmak. Bu hedefe ulaşmak için tüm spot ve vadeli kripto paritelerini arka planda milisaniyelik tarayan, mum formasyonları (PA), L2 derinlik anomalileri, CVD emilimi ve TJR SMC likidite tuzaklarını birleştirerek en yüksek kâr potansiyeline sahip fırsatları alt alta sıralayan otonom kuant motoru mimarisi.

---

## 1. Matematiksel Çerçeve: 60 Günde 2X Bileşik Büyüme Modeli

Kasayı 60 günde %100 büyütmek çılgınca kumar oynamayı değil, katı matematiksel disiplini gerektirir:

$$Equity(t) = Equity_0 \times (1 + r)^t$$
$$100 \times (1 + r)^{60} = 200 \implies r = 2^{1/60} - 1 \approx \%1.165 \text{ (Günlük Net Getiri Hedefi)}$$

```
+─────────────────────────────────────────────────────────────────────────────+
│                    60 GÜNDE 2X BİLEŞİK BÜYÜME PATİKASI                     │
+─────────────────────────────────────────────────────────────────────────────+
  Gün  0: $100.00  (Başlangıç)
  Gün 10: $112.28  (Günlük kâr hedefi: ~$1.30)
  Gün 20: $126.07  (Günlük kâr hedefi: ~$1.46)
  Gün 30: $141.55  (Yarı Yol: ~$1.64/gün)
  Gün 45: $168.32  (Günlük kâr hedefi: ~$1.95)
  Gün 60: $200.00  (HEDEF TAMAMLANDI - 2. DÖNGÜ BAŞLAR: 200$ ➔ 400$)
+─────────────────────────────────────────────────────────────────────────────+
```

### Kuant Kuralı: "Günde 1 Kaliteli İşlem Kuralı"
* Günlük **+%1.16** hedefine ulaşmak için günde 30 işlem açıp komisyona yenilmek yerine; **günde sadece 1 veya 2 adet $R:R \ge 1:2.5$ kalitesinde işlem** yeterlidir!
* Tek bir başarılı işlemde 100$'lık kasanın %12'si ile (3x kaldıraç = 36$ notional) %4'lük bir fiyat hareketinde net kâr: **+$1.44** (Günlük hedefin %124'ü).

---

## 2. 4 Katmanlı Otonom Analiz Motoru (Analysis Pipeline)

Sistem arka planda 50+ popüler USDT paritesini (`BTC`, `ETH`, `SOL`, `DOGE`, `AVAX`, `SUI`, `PEPE` vb.) eşzamanlı olarak tarar:

```mermaid
flowchart TD
    Scan["📡 Çoklu Parite Tarayıcı (Async WebSocket & REST Scanner)"]
    Scan --> L1["1. Katman: Mum & Price Action (PA) Filtresi"]
    L1 --> L2["2. Katman: TJR SMC Likidite & FVG Motoru"]
    L2 --> L3["3. Katman: L2 Emir Defteri & CVD/OBI Emilimi"]
    L3 --> L4["4. Katman: Komisyon Kalkanı & Net R:R Doğrulama"]
    L4 --> Rank["🏆 Canlı Fırsat Sıralama Tablosu (Opportunity Matrix)"]
```

### 2.1. Katman 1: Mum ve Price Action (PA) Okuyucu
* **Mikro-BOS (Break of Structure):** 1m ve 5m periyotlarında son swing tepesinin/dibinin kırılımı.
* **SFP (Swing Failure Pattern):** Tepe/dip seviyesinin üstüne/altına iğne (fitil) atıp gövdenin seviye içinde kapanması (Fakeout).
* **Engulfing & Pinbar Volatilitesi:** Fitil boyunun gövdeye oranının $> 2.5$ olması (kurumsal reddedilme).

### 2.2. Katman 2: TJR SMC Likidite & FVG Motoru
* **EQH / EQL Avı:** Eşit tepelerin veya diplerin süpürülmesi (Sweep).
* **Yenilenmiş FVG (Fair Value Gap):** Piyasa yapıcıların arkadan yeni destek ördüğü ve CE (%50) mıknatıs retestine hazır boşluklar.
* **PDH / PDL / Seans Zirve/Dip Temasları.**

### 2.3. Katman 3: L2 Emir Defteri ve CVD Emilimi (Spoofhound Çekirdeği)
* **Kümülatif Hacim Deltası (CVD) Uyumsuzluğu:** Fiyat yeni dip yaparken CVD'nin yükselmesi (Whale Bullish Absorption).
* **Gizli Iceberg Alıcı/Satıcı:** Tahtada görünmeyen kurumsal emirlerin piyasa emirlerini emmesi.
* **$OBI$ Tersine Dönüşü:** Emir defterinin agresif şekilde dönüş yönüne dolması ($OBI \ge +0.35$ veya $\le -0.35$).

### 2.4. Katman 4: Kuant Komisyon & Slippage Kalkanı
* Borsa komisyonları (Maker/Taker) ve ortalama spread düşüldükten sonra net beklenen kâr hesaplanır.
* **Net $R:R < 1:2.0$ ise sistem fırsatı eler!** Sadece komisyonu rahatça ezen fırsatlar panoya çıkar.

---

## 3. Veri Yapıları ve Rust Mimarisi (`src/scanner.rs`)

```rust
use crate::detector::Side;

/// 2x Bileşik Kasa Tarayıcı Fırsat Kartı
#[derive(Debug, Clone, PartialEq)]
pub struct CompoundingOpportunity {
    /// Parite sembolü (örn: "SOLUSDT")
    pub symbol: String,
    /// Sinyal yönü (`Side::Bid` = LONG, `Side::Ask` = SHORT)
    pub direction: Side,
    /// Formasyon / Setup adı
    pub setup_name: &'static str,
    /// Toplam Güven Skoru (0..100)
    pub score: u8,
    /// Giriş Fiyatı
    pub entry_price: f64,
    /// Stop-Loss Fiyatı (Balina zırhı arkasında)
    pub stop_loss: f64,
    /// TP1 Fiyatı (%50 Kâr Al & Breakeven)
    pub tp1_price: f64,
    /// TP2 Ana Hedef Fiyatı
    pub tp2_price: f64,
    /// Net Risk/Ödül Oranı (Komisyonlar düşülmüş)
    pub net_rr: f64,
    /// 100$ kasa için önerilen teminat ($ Margin, Kelly Cap %15)
    pub suggested_margin_usd: f64,
    /// Önerilen kaldıraç (1x - 3x)
    pub leverage: u8,
    /// Bu işlemden beklenen NET kâr ($ USD ve % Kasa Büyümesi)
    pub expected_net_profit_usd: f64,
    pub expected_growth_pct: f64,
    /// Günlük 2x hedefini karşılama yüzdesi (örn: %140)
    pub daily_goal_coverage_pct: f64,
    /// İşlemin anlık durumu (Fırsat, Hazır, Aktif, Kaçtı)
    pub status: OpportunityStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpportunityStatus {
    /// Mükemmel kurulum, giriş bölgesinde bekleniyor
    ReadyToSnipe,
    /// Onay bekleniyor (CVD / Retest teyidi)
    Watching,
    /// Fiyat giriş seviyesini aştı, kovalama
    Missed,
}
```

---

## 4. Canlı TUI Arayüzü: `[o]` Opportunity Matrix Dashboard Mockup

Terminalde yeni `[o]` (Opportunities) tuşuna basıldığında açılacak ekran tasarımı:

```
┌────────────────────────────────────────────────────────────────────────────────────────────────────────┐
│ 🚀 SPOOFHOUND 2X COMPOUNDING SCANNER │ KASA: $100.00 (Hedef: $200.00) │ GÜN: 1/60 │ GÜNLÜK HEDEF: +$1.16 │
├────────────────────────────────────────────────────────────────────────────────────────────────────────┤
│ SIRA │ PARİTE   │ YÖN   │ KURULUM / MODEL        │ SKOR │ GİRİŞ     │ SL / TP2    │ NET R:R │ POTANSİYEL KÂR │ HEDEF % │
├──────┼──────────┼───────┼────────────────────────┼──────┼───────────┼─────────────┼─────────┼────────────────┼─────────┤
│ #01  │ SOLUSDT  │ LONG  │ 🎯 EQL Sweep + Iceberg │ 94p  │ $142.50   │ $141.80/145 │ 1:3.5   │ +$3.15 (+%3.1) │ %271 🔥 │
│ #02  │ ETHUSDT  │ SHORT │ 🕳️ FVG CE Retest + OBI │ 88p  │ $2,580.00 │ 2595 / 2530 │ 1:2.8   │ +$2.45 (+%2.4) │ %211 ⭐ │
│ #03  │ SUIUSDT  │ LONG  │ 🏛️ Destek Kalesi + CVD │ 85p  │ $1.8250   │ 1.805/ 1.88 │ 1:2.5   │ +$2.10 (+%2.1) │ %181    │
│ #04  │ DOGEUSDT │ SHORT │ 💥 Fakeout + Absorbs.  │ 82p  │ $0.1580   │ 0.160/ 0.15 │ 1:2.2   │ +$1.85 (+%1.8) │ %159    │
│ #05  │ BTCUSDT  │ LONG  │ ⏳ Konsolidasyon Retest│ 72p  │ $68,200   │ 68000/69100 │ 1:1.9   │ VETO (Düşük RR)│  --  ⛔ │
├────────────────────────────────────────────────────────────────────────────────────────────────────────┤
│ 💡 GÜNLÜK STRATEJİ TAVSİYESİ:                                                                          │
│ ➔ 1 numaralı SOLUSDT işlemi 100$ kasanın %12'si ($12 x 3x = $36) ile açılırsa günlük 2x hedefini %271 │
│   oranında tek başına karşılar! Başka işlem açmaya gerek kalmaz.                                      │
└────────────────────────────────────────────────────────────────────────────────────────────────────────┘
```

---

## 5. Uygulama Adımları (Roadmap)

1. **Faz 29:** Milisaniyelik Karşı İtme (Delta Reversal) & Düşük Stoplu MSS motorunun tamamlanması.
2. **Faz 30:** TJR Smart Money HUD ve Canlı Confluence Kutusu entegrasyonu.
3. **Faz 31 (Yeni):** `Autonomous 2x Compounding Scanner`:
   - Arka planda 50 pariteyi asenkron tarayan `ScannerWorker`.
   - `[o]` kısayolu ile açılan sıralama tablosu ve otomatik tek-tık Sniper bilet entegrasyonu.

