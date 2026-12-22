<p align="center">
  <img src="apps/planpaint-desktop/assets/planpaint.ico" width="80" alt="PlanPaint icon"/>
</p>

<h1 align="center">PlanPaint</h1>

<p align="center">
  <strong>Mimari plan boyama motoru</strong><br>
  PDF planlarini renklendirin, malzeme dokular atayin, tek tikla disari aktarin.
</p>

<p align="center">
  <a href="#kurulum"><img src="https://img.shields.io/badge/platform-Windows-blue?style=flat-square" alt="Windows"/></a>
  <a href="LICENSE-MIT"><img src="https://img.shields.io/badge/license-MIT%2FApache--2.0-green?style=flat-square" alt="License"/></a>
  <img src="https://img.shields.io/badge/rust-1.88+-orange?style=flat-square&logo=rust" alt="Rust 1.88+"/>
  <img src="https://img.shields.io/badge/status-alpha-yellow?style=flat-square" alt="Alpha"/>
</p>

---

<!--
  Ekran goruntuleri ve GIF'ler icin:
  assets/screenshots/ klasorune ekleyin, asagidaki yorumlari acin.
-->

<!-- <p align="center">
  <img src="assets/screenshots/demo.gif" width="720" alt="PlanPaint demo"/>
</p> -->

## Ne yapar?

PlanPaint, PDF formatindaki mimari kat planlarini acip bolgeleri otomatik algilar, renk veya malzeme (ahsap, mermer, fayans vb.) atayarak profesyonel sunuma hazir ciktilar uretir.

```
PDF yukle  -->  Bolgeleri algila  -->  Renk/malzeme ata  -->  PNG/PDF disa aktar
```

### Ozellikler

| | |
|---|---|
| **Otomatik bolge algilama** | Odalari, merdivenleri, mobilyalari ve duvarlari otomatik tanir |
| **Duz renk & malzeme boyama** | Tek renk veya gercekci doku (ahsap, mermer, fayans, beton...) |
| **Cizgi koruma** | Boyama sirasinda orijinal cizgiler, yazilar ve olculer korunur |
| **PDF & PNG/TIFF disa aktarma** | Kaydetme dialogu ile istediginiz konuma |
| **Stil sistemi** | Onceden tanimli profiller ile tek tikla tum plani boyayin |
| **Geri al / Yinele** | Sinursiz undo/redo gecmisi |
| **MCP sunucusu** | AI ajanlar icin standart MCP arayuzu |
| **Tamamen yerel** | Bulut baglantisi gerektirmez, verileriniz sizde kalir |

## Kurulum

### Gereksinimler

- **Rust 1.88+** &mdash; [rustup.rs](https://rustup.rs)
- **PDFium** &mdash; PDF acma icin gerekli (`pdfium.dll`)
  - [PDFium releases](https://github.com/nicokoch/pdfium-lib/releases) sayfasindan indirin
  - `pdfium.dll` dosyasini uygulama ile ayni klasore koyun veya `PLANPAINT_PDFIUM_DLL` ortam degiskenini ayarlayin

### Derleme ve calistirma

```bash
# Repoyu klonlayin
git clone https://github.com/mertsyh/planpainter.git
cd planpainter

# Desktop uygulamasini derleyin ve calistirin
cargo run --release -p planpaint-desktop
```

### Hizli baslangic (CLI)

```bash
# Proje olustur
planpaint create proje-adi plan.pdf

# Bolgeleri analiz et
planpaint analyze proje-adi

# Bir bolgeyi boya
planpaint paint proje-adi --region 5 --color "#E0B080"

# Disa aktar
planpaint export proje-adi --format pdf
```

## Mimari

```
apps/
  planpaint-desktop   Masaustu uygulamasi (egui + wgpu)
  planpaint-cli       Komut satiri araci
  planpaint-mcp       AI ajanlar icin MCP sunucusu

crates/
  planpaint           Ana facade — public API
  planpaint-domain    Is kurallari, tip tanimlari
  planpaint-vision    Goruntu analizi, bolge algilama
  planpaint-raster    Piksel islemleri, boya birlestirme
  planpaint-store-fs  Dosya sistemi deposu
  planpaint-pdf-*     PDF okuma ve yazma
```

Bagimliliklar her zaman iceriye dogru akar — domain katmani hicbir dis kutupaneye bagimli degildir.

## Desteklenen malzemeler

Klasorden toplu icerik aktarimi ile istediginiz dokuyu ekleyebilirsiniz. Ornek kategoriler:

| Kategori | Ornek |
|----------|-------|
| Ahsap | Mese, Ceviz, Kayun, Bambu |
| Fayans | Kare, Metro, Mozaik |
| Mermer | Beyaz, Gri, Siyah |
| Beton | Duz, Cilali |
| Tugla | Kirmizi, Krem |
| Metal | Celik, Bakir |
| Deri, Kumas, Tas, Terrazzo... | |

> Tum malzemeler [ambientCG](https://ambientcg.com) kaynaklarindan CC0 lisanslidir.

## Ekran goruntuleri

<!--
  Asagidaki alana ekran goruntuleri ekleyin:

  ![Plan yukleme](assets/screenshots/import.png)
  ![Boyama](assets/screenshots/painting.png)
  ![Disa aktarma](assets/screenshots/export.png)
-->

> Ekran goruntuleri yaklnda eklenecek. Uygulamayi derleyip kendiniz deneyebilirsiniz!

## Katkida bulunma

Katki rehberi icin [CONTRIBUTING.md](CONTRIBUTING.md) dosyasina bakin.

```bash
# Testleri calistirin
cargo test --workspace

# Lint kontrolu
cargo clippy --workspace --all-targets -- -D warnings
```

## Lisans

Iki lisanstan birini secebilirsiniz:

- [MIT](LICENSE-MIT)
- [Apache License 2.0](LICENSE-APACHE)

---

<p align="center">
  <sub>Rust ile yazildi</sub>
</p>
