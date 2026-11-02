---
name: market-microstructure-analysis
description: >-
  Kuant trader ve piyasa mikro-yapısı (market microstructure) uzmanı kılavuzu.
  L2/L3 emir defteri dengesizliği (OBI), Kümülatif Hacim Deltası (CVD), likidite kaleleri,
  balina manipülasyonları (spoofing/iceberg), piyasa baskını (market sweep) ve
  fiyat anomalilerini analiz etme ve yorumlama standartlarını belirler.
---

# 📊 Market Microstructure & Algorithmic Trading Analysis

Bu beceri dokümanı (`SKILL.md`), yüksek frekanslı emir defteri (Orderbook) mikro-yapısını, likidite hareketlerini ve profesyonel piyasa yapıcı (Market Maker) ile balina stratejilerini analiz etmek için hazırlanmıştır.

---

## 🎯 1. Analiz Metodolojisi & Temel Kavramlar

### A. Likidite Duvarları vs. Gerçek Talep (Passive vs. Aggressive Liquidity)
- **Pasif Likidite (Limit Orders):** Borsaların emir defterinde bekleyen taahhütlerdir. Bağlayıcılığı yoktur; milisaniyeler içinde iptal edilebilir. Piyasa psikolojisini yönlendirmek (fear/greed tetiklemek) için en sık kullanılan araçtır.
- **Agresif Likidite (Market Orders / Aggressors):** Tahtadaki likiditeyi tüketen (consume eden) anlık emirlerdir. Komisyonu daha yüksektir ve piyasa fiyatını doğrudan bu emirler belirler.

### B. OBI ve CVD Etkileşim Matrisi (Regime Matrix)

Kuant masalarında emir defteri ve işlem akışı 4 ana rejimde sınıflandırılır:

| OBI (Bekleyen Emirler) | CVD (İşlem Akışı) | Piyasa Rejimi (Microstructure State) | Beklenen Hareket / Karar |
| :--- | :--- | :--- | :--- |
| **Pozitif (Alıcı Baskısı)** | **Pozitif (Agresif Alıcılar)** | **Gerçek Boğa İtişi (True Bullish Momentum)** | Fiyat dirençleri kırar, trend devamı. |
| **Pozitif (Alıcı Duvarı)** | **Negatif (Agresif Satıcılar)** | **Emilme / Absorpsiyon (Bullish Absorption)** | Alış duvarı sahte değilse satıcılar tükenir; duvar spoofing ise sert çöküş gelir. |
| **Negatif (Satıcı Duvarı)** | **Pozitif (Agresif Alıcılar)** | **Duvar Eritme (Breakout Pressure)** | Satıcı duvarı market emirleriyle eritiliyorsa yukarı yönlü sert patlama (squeeze). |
| **Negatif (Satıcı Baskısı)** | **Negatif (Agresif Satıcılar)** | **Gerçek Ayı Baskısı (True Bearish Momentum)** | Destekler ardı ardına kırılır, panik satışı. |

---

## 🔍 2. Manipülasyon Analizi & Senaryolar

### 1. Spoofing (Sahte Duvar Tuzağı)
- **Nasıl Yapılır?** Balina en iyi alış/satış seviyesinin hemen arkasına 500 bin - 2 milyon dolarlık dev bir limit emir koyar. Küçük yatırımcı veya algoritmalar "Burada devasa destek var, fiyat düşmez" diyerek piyasa emriyle alım yapar. Fiyat 1-2 kademe yükseldiği anda balina asıl malını yüksekten satar ve sahte alış duvarını sıfır işlem görerek **iptal eder**.
- **SpoofHound Tespiti:** Duvarın ömrü $\le 5\text{s}$ ve doluluk oranı $\le \%5$ ise `👻 SPOOFING` olarak damgalanır.

### 2. Iceberg (Buzdağı / Gizli Emir)
- **Nasıl Yapılır?** Kurumsal bir fon piyasayı uyandırmadan 100 BTC satmak ister. Tek seferde koyarsa tahta çöker. Bunun yerine borsanın iceberg emir API'sini kullanarak tahtada sadece 1 BTC gösterir; 1 BTC satıldıkça arka plandan otomatik yeni 1 BTC yenilenir.
- **SpoofHound Tespiti:** Fiyat kademesindeki görünür hacim 1 BTC olmasına rağmen o fiyatta 5-10 BTC işlem gerçekleşirse `🧊 ICEBERG` olarak ifşa edilir.

### 3. Market Sweep (Kademe Süpürme)
- **Nasıl Yapılır?** Bir aktör acil çıkış yapmak veya likiditeyi patlatmak için tek bir büyük piyasa emriyle tahtadaki ilk 5-10 kademeyi milisaniyeler içinde süpürür.
- **SpoofHound Tespiti:** Kısa pencerede kademeleri boşaltan agresif hacim patlaması `💥 AGRESİF BASKIN` olarak yakalanır.

---

## 🛡️ 3. Likidite Kaleleri (Support / Resistance Clusters)

- **Destek Kalesi (`🛡️ Destek`):** Mevcut fiyata en yakın ve tahtadaki toplam alış derinliğinin önemli bir yüzdesini oluşturan en büyük alış kümelenmesi.
- **Direnç Kalesi (`⚔️ Direnç`):** Fiyatın önünü kesen en büyük kurumsal satış kümelenmesi.
- **Analitik Kriter:** Kale büyüklükleri mutlak adet yerine anlık Dolar ($) değeri ve orta fiyata olan yüzdesel uzaklığı ($\pm\%$) ile takip edilir.

