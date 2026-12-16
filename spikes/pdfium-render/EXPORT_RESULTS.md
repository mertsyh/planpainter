# Spike 0.6 — PDF export of room paint

- **Date:** 2026-12-16
- **Task:** `docs/TASKS.md` 0.6, D-018, TR-22.
- **Code:** `spikes/pdfium-render/src/export.rs`, run with `spike-pdfium-render export`.
- **Raw output:** `target/spike-0.4/export.json`, plus the output PDFs and PNG renders in `target/spike-0.4/export/`.

## Question

Which way of writing room paint into the PDF keeps the drawing intact? "Intact" means:
- lines and text stay visible and dark;
- text stays extractable;
- the original bytes are preserved;
- it works on pages with opaque white fills, rotation, CropBox, UserUnit and messy graphics state;
- the file stays small.

## Method

Four input pages:
- `apartment`;
- `apartment-white-bg` (an opaque white rectangle under the drawing);
- `apartment-combined` (Rotate 270, CropBox, UserUnit 2, white background, OCG);
- `apartment-dirty-state`: the white-background page plus a trailing content stream that leaves `cm`, colour and line width changed. It renders identically, as some CAD exports do.

Five rooms get five pastel colours. Each method writes the paint as an **incremental update** (lopdf `IncrementalDocument`). Placement uses `PageGeometry::page_to_user` from the 0.5 spike.

| Method | How |
|---|---|
| `multiply-overlay` | Original contents wrapped as `[q] + original + [Q, paint]`; vector room fills with ExtGState `/BM /Multiply` |
| `multiply-overlay-nowrap` | Ablation: same, without the `q`/`Q` isolation |
| `underlay` | Vector fills placed *before* the original content, normal blend |
| `raster-overlay` | One RGB paint image + DeviceGray soft mask at 150 dpi (the analysis grid), Multiply; image matrix from the canvas size so image pixels land on grid pixels |
| `full-raster` | Page rendered by PDFium at 150 dpi, multiplied in Rust, embedded as the only page content |

Every output is checked as follows:
1. It is re-parsed, and must keep the original page geometry.
2. It is re-rendered with PDFium (matrix mode) at 150 and 300 dpi.
3. The render is compared with the *intended* result: original render × paint colour on room pixels.

Metrics are computed on "core" pixels, at least 2 px (150 dpi) or 4 px (300 dpi) from any label change:

| Metric | Meaning |
|---|---|
| `paint_ok` | Share of room pixels within 6/255 of the intended colour |
| `spill` | Non-room pixels changed by more than 6/255 |
| `walls` | Wall darkness, output / original |
| `ink` | Share of original ink pixels inside rooms that are still as dark as intended |
| `text` | Labels found by PDFium text extraction |
| `prefix` | The original bytes are an exact prefix of the output |

## Results

Representative rows. The full table is in `export.json`. `apartment` and `apartment-white-bg` give the same overlay numbers.

| Input | Method | dpi | paint_ok | spill | walls | ink | text | bytes | prefix |
|---|---|---:|---:|---:|---:|---:|---:|---:|:-:|
| white-bg | multiply-overlay | 150 | 0.9998 | 0 | 1.000 | 0.997 | 7/7 | 4 107 | yes |
| combined | multiply-overlay | 150 / 300 | 1.0000 | 0 | 1.000 | 1.000 | 7/7 | 4 382 | yes |
| dirty-state | multiply-overlay | 150 | 0.9998 | 0 | 1.000 | 0.997 | 7/7 | 4 517 | yes |
| dirty-state | **multiply-overlay-nowrap** | 150 | **0.208** | 0.0006 | 1.000 | 0.719 | 7/7 | 4 439 | yes |
| white-bg / combined / dirty | **underlay** | 150 | **0.004** | 0 | 1.000 | 0.668 | 7/7 | ~4 000 | yes |
| apartment (all inputs) | raster-overlay | 150 / 300 | 1.0000 | 0 | 1.000 | 1.000 | 7/7 | ~42 100 | yes |
| apartment | full-raster | 150 | 1.0000 | 0 | 1.000 | 1.000 | **0/7** | 65 758 | yes |
| apartment | full-raster | 300 | 0.966 | 0.0002 | 1.000 | **0.399** | **0/7** | 65 758 | yes |
| combined | full-raster | 150 | 0.974 | 0.0002 | 1.000 | 0.418 | 0/7 | 66 100 | yes |

The original file is 3 400–4 000 bytes.

## Findings

1. **Multiply overlay works on every input.**
   - Correct colour on ≥ 99.98% of room pixels; lines, hatches and text stay dark; no spill.
   - Text remains extractable.
   - Original bytes are preserved, and the file grows by only ~700 bytes.
   - This is the D-018 default candidate, now with evidence.
2. **Isolating the original content is mandatory.** Without `q … Q` around the original streams, the overlay inherits the leftover `cm` and lands in the wrong place: only 21% of the paint was correct on `dirty-state`.
   - Rule for the engine: always write `[q] + original + [Q] + paint`.
   - Never use a single trailing stream.
3. **Underlay fails on opaque white fills, as TR-22 predicted.** On a plain page it is perfect. Any white background rectangle hides the paint completely: 0.4% correct.
   - It cannot be a default.
   - It also gives no benefit over Multiply here.
4. **Raster overlay is pixel-exact at the analysis grid and needs no vector outlines.**
   - It is ~10× larger: 42 KB for an A3 page at 150 dpi, flate-compressed.
   - Room edges are quantized to the 150-dpi grid. The core metric hides this, so the edge quality at higher zoom is unmeasured here.
   - It is the right fallback when only a mask exists.
5. **Full rasterization destroys the drawing's qualities.**
   - Text is lost (0/7).
   - Lines blur when viewed above the raster DPI: only 40% of ink pixels stay dark at 300 dpi.
   - On the rotated, UserUnit page, even the 150-dpi re-render is not exact (97.4%), which suggests PDFium resamples rotated images.
   - It must stay a last resort and be reported, as D-018 says.
6. **The 0.5 transform is sufficient for export.** All overlays landed correctly on the rotated, cropped, UserUnit 2 page using only `page_to_user`.

## Limitations

- **One renderer.** Only PDFium re-renders the output. Multiply is standard PDF 1.4 transparency, but Acrobat, pdf.js, macOS Preview and printers were not checked. That is the main open risk for D-018.
- **Synthetic pages only.** No annotations, existing transparency groups, encrypted or signed PDFs, or object-stream/xref-stream inputs.
  - Signed PDFs: an incremental update keeps the signature valid only for the signed revision. That needs a policy decision.
- **Partial validation.** No PDF/A or validator check (qpdf/veraPDF not installed). The output is validated only by lopdf re-parsing and PDFium rendering.
- **Approximate room fills.** Rooms are vector polygons from the ground truth; the real engine will produce outlines from masks (0.7).
