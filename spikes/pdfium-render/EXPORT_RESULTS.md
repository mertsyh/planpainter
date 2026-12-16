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
| `raster-overlay` | One RGB paint image + DeviceGray soft mask at 150 dpi (the analysis grid), Multiply. Under transparent pixels the image is dark magenta, not white, so a broken mask would show. |
| `raster-overlay-nomask` | Control: the same image without `/SMask` |
| `full-raster` | Page rendered by PDFium at 150 dpi, multiplied in Rust, embedded as the only page content |

Every output is checked as follows:
1. It is re-parsed, and must keep the original page geometry.
2. It is re-rendered with PDFium (matrix mode) at 150 and 300 dpi.
3. The render is compared per pixel with the *intended* result: original render × paint colour on room pixels. Tolerance is 6/255 per channel.

Pixels fall into four classes:
- **core:** at least 2 px (150 dpi) or 4 px (300 dpi) from a label change;
- **edge band:** the remaining room and non-room pixels;
- **doorways:** ignore-label pixels, reported separately;
- **wall core.**

| Column | Meaning |
|---|---|
| `core_ok` | Share of room-core pixels within tolerance |
| `max` | Largest channel error on room-core pixels |
| `inexact` | Room-core pixels with any channel ≠ intended |
| `all_ok` | Share of **all** room pixels, edge band included, within tolerance |
| `edgeX` | Room edge-band pixels outside tolerance |
| `spill` | Share of non-room core pixels changed by more than 6/255 |
| `eSpl` | Non-room edge-band pixels changed |
| `door` | Doorway pixels changed |
| `ink` | Share of room-core ink pixels still as dark as intended |
| `text` | Labels found by PDFium text extraction |
| `prefix` | The original bytes are an exact prefix of the output |

## Results

Representative rows. The full table is in `export-summary.txt` and `export.json`. `apartment` and `apartment-white-bg` give identical overlay numbers.

| Input | Method | dpi | core_ok | max | all_ok | edgeX | spill | eSpl | door | ink | text | bytes |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| white-bg | multiply-overlay | 150 | 0.9998 | 72 | 0.9991 | 1 606 | 0 | 0 | 166 | 0.997 | 7/7 | 4 107 |
| white-bg | multiply-overlay | 300 | 1.0000 | 71 | 0.9994 | 5 238 | 0 | 0 | 332 | 0.999 | 7/7 | 4 107 |
| combined | multiply-overlay | 150 | 1.0000 | 2 | 0.9993 | 1 606 | 0 | 0 | 166 | 1.000 | 7/7 | 4 382 |
| dirty-state | multiply-overlay | 150 | 0.9998 | 72 | 0.9991 | 1 606 | 0 | 0 | 166 | 0.997 | 7/7 | 4 517 |
| dirty-state | **multiply-overlay-nowrap** | 150 | **0.208** | 88 | 0.208 | 21 577 | 0 | 0 | 2 075 | 0.719 | 7/7 | 4 439 |
| apartment (plain) | underlay | 150 | 1.0000 | 2 | 0.9993 | 1 606 | 0 | 0 | 166 | 1.000 | 7/7 | 3 989 |
| white-bg / combined / dirty | **underlay** | 150 | **0.004** | 64 | 0.005 | 23 846 | 0 | 0 | 0 | 0.668 | 7/7 | ~4 000 |
| white-bg | raster-overlay | 150 | 1.0000 | 1 | 1.0000 | 0 | 0 | 0 | 0 | 1.000 | 7/7 | 37 550 |
| white-bg | raster-overlay | 300 | 1.0000 | 1 | 0.9966 | 29 878 | 0 | 0 | 1 663 | 1.000 | 7/7 | 37 550 |
| combined | raster-overlay | 150 | 1.0000 | 1 | 0.9986 | 3 126 | 0 | 0 | 166 | 1.000 | 7/7 | 37 828 |
| white-bg | **raster-overlay-nomask** | 150 | 1.0000 | 1 | 1.0000 | 0 | **0.938** | 29 415 | 5 810 | 1.000 | 7/7 | 37 538 |
| white-bg | full-raster | 150 | 1.0000 | 0 | 1.0000 | 0 | 0 | 0 | 0 | 1.000 | **0/7** | 65 790 |
| white-bg | full-raster | 300 | 0.966 | 224 | 0.962 | 39 567 | 0.0002 | 37 206 | 2 026 | **0.399** | **0/7** | 65 790 |
| combined | full-raster | 150 | 0.974 | 193 | 0.973 | 4 182 | 0.0002 | 7 394 | 198 | 0.418 | 0/7 | 66 100 |

The original file is 3 400–4 000 bytes. Room pixels total ~1.86 M at 150 dpi and ~7.4 M at 300 dpi.

## Findings

1. **Multiply overlay is correct on every input, within PDFium's vector edge behaviour.**
   - **Interiors:** 99.98–100% of room-core pixels are within tolerance.
   - **Whole rooms:** 99.91–99.94% of all room pixels, edges included, are within tolerance.
   - **Edges:** the misses are a band along room edges (1 606 px at 150 dpi), plus 166 changed doorway pixels where paint bleeds into the opening.
     - The plain-page underlay, a normal-blend fill, shows exactly the same edge and doorway counts. So this is PDFium's rasterisation of the room polygon edge (pixel snapping, 0.4 R3), not the blend mode or the placement.
     - The bleed is a ≤ 1 px registration tolerance at room edges; it is not exact.
   - **Ink inside rooms:** the core maximum of 71–72 on unrotated pages comes from a few hundred anti-aliased text and line pixels, where PDFium's multiply of partial coverage differs from multiplying the final pixels; 99.7% of ink stays as dark as intended.
   - **Everything else holds:** no spill in core non-room areas or in the non-room edge band; walls stay dark; all text remains extractable; the original bytes are a prefix of the output; the file grows by ~700 B.
2. **Isolating the original content is mandatory.** Without `q … Q` around the original streams, the overlay inherits the leftover `cm`, and only 21% of the paint is correct on `dirty-state`.
   - Rule for the engine: always write `[q] + original + [Q] + paint`.
3. **Underlay fails on opaque white fills: 0.4% correct.** It cannot be a default.
4. **Raster overlay matches the analysis grid within one intensity level, and its soft mask works.**
   - At 150 dpi it is not bit-exact: ~46 000 core pixels are off by 1/255 (rounding). There are no edge misses on unrotated pages.
   - Viewed at 300 dpi, its 150-dpi edges are quantized: 29 878 room-edge pixels fall outside tolerance.
   - On the rotated, UserUnit page, 3 126 edge pixels miss even at 150 dpi, so PDFium resamples rotated images.
   - The control without `/SMask` spills onto 94% of non-room pixels, so the mask is what keeps the rest of the page clean.
   - It is ~9× larger than the vector overlay, so it is a fallback when only a mask exists.
5. **Full rasterization destroys the drawing's qualities.**
   - Text is lost (0/7).
   - Lines blur above the raster DPI: only 40% of ink stays dark at 300 dpi.
   - It is not exact on rotated pages.
   - It stays a last resort and must be reported (D-018).
6. **The 0.5 transform is sufficient for export.** Overlays land on the rotated, cropped, UserUnit 2 page using only `page_to_user`. Placement accuracy is the same ≤ 1 px edge tolerance as on unrotated pages.

## Review corrections (Codex, `docs/CODEX_0.6_REVIEW.md`)

The first version of this report:
- measured core pixels only, and claimed "≥ 99.98%" and "no spill";
- called the raster overlay "pixel-exact";
- used a white image under the mask, which would hide a broken mask.

All three were corrected above: edge and doorway counts, a non-white masked colour with an unmasked control, and the maximum error and inexact counts.

## Limitations

- **One renderer.** Only PDFium re-renders the output. Multiply is standard PDF 1.4 transparency, but Acrobat, pdf.js, macOS Preview and printers were not checked. That is the main open risk for D-018.
- **Synthetic pages only.** No annotations, existing transparency groups, encrypted or signed PDFs, or object-stream/xref-stream inputs.
  - Signed PDFs: an incremental update keeps the signature valid only for the signed revision. That needs a policy decision.
- **Partial validation.** No PDF/A or validator check (qpdf/veraPDF not installed). The output is validated only by lopdf re-parsing and PDFium rendering.
- **Approximate room fills.** Rooms are vector polygons from the ground truth; the real engine will produce outlines from masks (0.7).
