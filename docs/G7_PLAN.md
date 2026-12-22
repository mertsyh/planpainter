# G7 — Sağlamlaştırma ve Paketleme Planı

## Mevcut durum (2026-12-22)

| Dosya | Boyut |
|---|---|
| `planpaint-desktop.exe` | 18 MB |
| `planpaint.exe` (CLI) | 5.0 MB |
| `planpaint-mcp.exe` | 5.4 MB |
| `pdfium.dll` | 7.5 MB |
| **Toplam** | **~36 MB** |

- Release profili yok (`[profile.release]` tanımsız — Cargo varsayılan opt-level=3).
- LTO, strip, codegen-units ayarlanmamış.
- 474 bağımlılık (dependency tree).
- `deny.toml` mevcut ama CI'da çalışmıyor.
- Installer yok; kullanıcı `cargo build` yapıyor.
- Bellek bütçesi tanımsız.

---

## Faz 1 — Binary boyutu küçültme

**Hedef:** Toplam paket ≤ 20 MB (pdfium.dll dahil).

| Adım | Ne | Beklenen etki |
|---|---|---|
| 1.1 | `[profile.release]`: `lto = "thin"`, `codegen-units = 1`, `strip = true`, `opt-level = "s"` | %30-50 küçülme |
| 1.2 | `opt-level = "s"` yerine `"z"` denemesi, hangisi daha küçükse onu seç | ek %5-10 |
| 1.3 | `panic = "abort"` (unwinding kodu kaldırılır) | ek %5-10 |
| 1.4 | Gereksiz feature'ları kapat (egui demo, wgpu trace/validation vb.) | değişken |
| 1.5 | UPX veya benzeri sıkıştırma **değerlendirmesi** (AV false positive riski varsa atla) | %50-60 ama riskli |

**Kabul:** `planpaint-desktop.exe` ≤ 8 MB, CLI ≤ 2 MB, MCP ≤ 2 MB, toplam (pdfium dahil) ≤ 20 MB.

---

## Faz 2 — Bellek optimizasyonu

**Hedef:** 8 GB RAM'de A0 plan 300 dpi'da çökmeden çalışsın; 4 GB'da uyarı versin.

| Adım | Ne |
|---|---|
| 2.1 | Başlangıçta bellek bütçesi hesapla: kullanılabilir fiziksel RAM'in %60'ı |
| 2.2 | PDF render için tile boyutunu bütçeye göre ayarla (büyük planlarda otomatik dpi düşür) |
| 2.3 | Label-map ve paint layer'ı lazy yükle, sayfa değişince önceki sayfayı serbest bırak |
| 2.4 | Texture cache'i sınırla (toplam ≤ 128 MB, LRU eviction) |
| 2.5 | Bellek aşımı algılama: `GlobalAlloc` wrapper veya platform API; aşılırsa status bar uyarı |
| 2.6 | 4 GB test: `--max-mem 4G` simülasyon flag'i ekle (sadece debug build) |

**Kabul:** `ezgi-cati.pdf` (A3) → 300 dpi, peak < 1 GB. Frej 01 (A1) → 300 dpi, peak < 2 GB. Bellek hatası yoksa uygulama kapanmaz.

---

## Faz 3 — Kararlılık ve hata dayanıklılığı

**Hedef:** Bozuk PDF, disk dolması, kilit çakışması gibi durumlarda uygulama çökmez, net mesaj verir.

| Adım | Ne |
|---|---|
| 3.1 | PDFium worker thread'e `catch_unwind` ekle: panik yakalanır, hata mesajı gönderilir, engine durur ama uygulama kapanmaz |
| 3.2 | Disk yazma hataları (doluluk, izin): her `fs::write` / `append` sonucu kontrol, status bar'da göster |
| 3.3 | Proje başına tek instance: uygulama açılırken `project.lock` kontrol, açıksa uyarı ver |
| 3.4 | Temiz kapanış: pencere kapanırken PDFium worker join, lock dosyası sil |
| 3.5 | Bozuk `history.jsonl` kurtarma: parse hatası olan satırları atla, uyarı göster |
| 3.6 | Bozuk `project.json` kurtarma: salt okunur modda aç, düzenlemeyi engelle |

**Kabul:** 10 farklı bozuk PDF testi — hiçbiri crash yapmaz. Disk dolu simülasyonu — veri kaybı yok.

---

## Faz 4 — Performans

**Hedef:** Açılış < 1 saniye, sayfa değiştirme < 0.5 saniye, boyama < 0.3 saniye.

| Adım | Ne |
|---|---|
| 4.1 | Profiling: `cargo flamegraph` ile açılış ve boyama darboğazlarını bul |
| 4.2 | Startup: font yüklemeyi lazy yap, ilk frame'i paint layer olmadan göster |
| 4.3 | Paint layer: incremental güncelleme (sadece değişen bölgeyi yeniden çiz) |
| 4.4 | Outline cache: sayfa değişiminde temizle ama aynı sayfada koru |
| 4.5 | egui repaint: `request_repaint()` sadece değişiklik varsa, idle'da CPU %0 |

**Kabul:** `--bench` modunda Frej 01 açılış → ilk çerçeve < 2 saniye, idle CPU < %1.

---

## Faz 5 — Platform ve uyumluluk testi

**Hedef:** Windows 10/11, farklı DPI, farklı GPU'lar, Türkçe yollar.

| Adım | Ne |
|---|---|
| 5.1 | DPI scaling: 100%, 125%, 150%, 200% test (egui'nin `pixels_per_point` doğru mu) |
| 5.2 | GPU: Intel integrated, NVIDIA, AMD testi; WARP fallback (RDP üzerinden) |
| 5.3 | Türkçe yollar: `C:\Kullanıcılar\Ömer\Çatı Planı.pdf` ile create/analyze/paint/export |
| 5.4 | Windows 10 (21H2+) minimum destek teyidi |
| 5.5 | Uzun dosya yolları (260+ karakter): `\\?\` prefix testi |

**Kabul:** Her test senaryosu geçer, ya da bilinen kısıtlama belgelenir.

---

## Faz 6 — Paketleme ve dağıtım

**Hedef:** GitHub'dan indirip çalıştırılabilir tek paket; Rust/cargo gerekmez.

| Adım | Ne |
|---|---|
| 6.1 | Portable zip: `planpaint-desktop.exe`, `planpaint.exe`, `planpaint-mcp.exe`, `pdfium.dll`, `THIRD_PARTY_NOTICES.txt` |
| 6.2 | Uygulama ikonu: `.ico` dosyası, `winres` crate ile exe'ye gömülü |
| 6.3 | Versiyon bilgisi: exe'de File Version, Product Name, Company Name (winres) |
| 6.4 | Installer (Inno Setup): kurulum sihirbazı, başlat menüsü kısayolu, kaldırma desteği |
| 6.5 | PDFium otomatik: installer pdfium.dll'i exe'nin yanına koyar, `setup-pdfium` gerekmez |
| 6.6 | `THIRD_PARTY_NOTICES.txt` oluşturma: `cargo-about` veya `cargo deny` ile lisansları topla |

**Kabul:** Temiz Windows 10 makineye installer ile kur → çalıştır → PDF aç → boya → export. Hiçbir ek bağımlılık gerekmez.

---

## Faz 7 — CI ve otomatik kalite kontrolü

**Hedef:** Her push'ta build, lint, test, lisans kontrolü ve paket oluşturma.

| Adım | Ne |
|---|---|
| 7.1 | GitHub Actions: `cargo check`, `cargo clippy`, `cargo test`, `cargo deny check` |
| 7.2 | Release workflow: tag push'ta → release build → zip ve installer oluştur → GitHub Release'e yükle |
| 7.3 | Binary boyut takibi: CI'da boyutları yazdır, önceki release ile karşılaştır |
| 7.4 | `cargo deny check licenses` → izinsiz lisans varsa CI fail |

**Kabul:** `main` branch'e merge edilen her PR CI'dan geçmiş olmalı. Release tag'i otomatik paket oluşturur.

---

## Öncelik sırası

1. **Faz 1** (binary boyutu) — en hızlı kazanç, risk düşük
2. **Faz 3** (kararlılık) — kullanıcı deneyimi için kritik
3. **Faz 2** (bellek) — büyük planlar için şart
4. **Faz 6** (paketleme) — dağıtım için şart
5. **Faz 4** (performans) — kullanıcı memnuniyeti
6. **Faz 5** (uyumluluk) — geniş kullanıcı kitlesi
7. **Faz 7** (CI) — uzun vadeli kalite

---

## Risk tablosu

| Risk | Etki | Azaltma |
|---|---|---|
| UPX → AV false positive | Kullanıcılar çalıştıramaz | UPX kullanma, sadece LTO+strip |
| pdfium.dll büyük (7.5 MB) | Paket boyutu şişer | Sıkıştırılmış zip'te ~3 MB; kabul et |
| egui/wgpu GPU uyumsuzluğu | Bazı makinelerde açılmaz | WARP fallback otomatik, `--warp` flag mevcut |
| A0 600 dpi bellek taşması | Crash | dpi'ı bütçeye göre otomatik düşür |
| Türkçe karakter path sorunu | Dosya açılmaz | Zaten UTF-8, test ile teyit |
