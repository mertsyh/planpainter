# ADR 0002: PDF export strategy

- Status: Proposed
- Date: 2026-12-16
- Decision owners: maintainer
- Decision: D-018. Evidence: spike 0.6 (`spikes/pdfium-render/EXPORT_RESULTS.md`, corrected after `docs/CODEX_0.6_REVIEW.md`). See TR-22.

## Context

Painted rooms must be written back into the user's PDF without damaging it. Lines and text must stay visible and dark, text must stay extractable, the original bytes should be preserved, and the result must be correct on real CAD output. Real CAD output includes opaque white fills, rotated or cropped pages, UserUnit, and content streams that leave the graphics state modified.

## Options

Measured in 0.6 by re-rendering every output with PDFium.

| Option | Result |
|---|---|
| **Vector Multiply overlay** after the original content | Correct on all inputs: 99.98–100% of room interiors and 99.91–99.94% of all room pixels, with a ≤ 1 px edge band and doorway bleed. No spill outside rooms, 7/7 text labels, +~700 B |
| Underlay before the original content | Fails on any opaque white fill: 0.4% correct |
| Raster overlay (image + soft mask, Multiply) | Room interiors within 1/255 at the analysis grid. Edges are not exact: on the rotated, cropped, UserUnit page, 3 126 edge pixels fall outside 6/255 and 166 doorway pixels change, even at the analysis DPI; quantized edges when viewed at higher DPI. ~9× larger |
| Full page rasterization | Text lost (0/7), lines blur (40% ink kept at 2× DPI) |

## Decision

1. **Default: vector fills with ExtGState `/BM /Multiply`, written as an incremental update.**
   - Page contents become `[q] + original streams + [Q] + paint stream`. The isolation is mandatory: without it only 21% of the paint was correct on a "dirty state" input.
   - **What is painted:** the *effective paint area*, the single area derived by replaying the operation log (ADR 0003):
     - mask corrections, exclusions and the child-selection policy;
     - protection always takes precedence.

     PNG and PDF export both use this area.
   - **Vector export condition:** vector export is allowed only when a canonical page-space outline represents that area faithfully. Otherwise the corrected raster mask is used (decision 2).
   - **Placement** uses `page_to_user` (ADR 0001).
   - Spike 0.6 tested ground-truth polygons only; checking effective-area export against masks is Phase 3 work.
   - The original bytes are an exact prefix of the output.
2. **Fallback: raster overlay** with a soft mask at the analysis grid, Multiply. Used when the effective paint area has no faithful vector outline.
   - **Before acceptance:** regression tests for registration of the mask on rotated pages and for protected areas, because edge pixels are not exact (see Options).
3. **Last resort: full rasterization.** Only on explicit request. It must be reported in the export result, because it removes text and vector quality.
4. **Underlay is not offered.**
5. **Writer technology: lopdf `IncrementalDocument`** (MIT, pure Rust). It is already used for metadata (ADR 0001).
6. **Raster (PNG) export: 8-bit sRGB-encoded Multiply is the reference composition (TR-09).** PDF export is evaluated against it.
   - **They do not agree exactly.** PDFium blends partial coverage before multiplying, so anti-aliased text and lines differ by up to 72/255 (0.6).
   - **Agreement is measured per pixel class** — interiors, ink, boundaries, doorways and protected areas — using the class-specific tolerances in `docs/QUALITY_METRICS.md`.

## Consequences

- **Benefits:** minimal file growth, text and vectors preserved, original bytes untouched, and robust to white fills and leftover graphics state.
- **Open risks:**
  - **Only PDFium has re-rendered the output.** Acrobat, pdf.js, macOS Preview and print paths are unverified. Multiply is standard PDF 1.4 transparency, but this check is required before the status is set to Accepted.
  - **Signed PDFs:** an incremental update keeps the signature valid only for the signed revision. A policy is needed: warn, refuse, or write a copy.
  - **Encrypted PDFs:** lopdf rejects incremental saves of still-encrypted input; that becomes a clear error.
  - **Existing transparency groups, annotations and object/xref streams** have not been tested.
  - **No PDF validator** (qpdf/veraPDF) has been run on the output yet.
- **Implementation (task 3.9, 2026-12-17):**
  - The effective paint area is traced along pixel edges, which represents the mask exactly; so solid paints always use decision 1 (vector Multiply) and decision 2 is not needed for them.
  - Textures are RGB images clipped by the same outline (a clip path in place of a soft mask), `/Multiply` or `/Darken`. Images are drawn 0.01 px inside their box, because PDFium rounds the device box outward and otherwise stretches the image by a pixel.
  - Measured on the fixtures (including Rotate 270 + CropBox + UserUnit 2) and one real AutoCAD plan: 0 failing core pixels against the reference composition over the colour source render. The Windows PDF engine renders the output correctly as a second viewer. Signed sources are written with a warning; encrypted sources are refused.
- **Follow-up:** a viewer check in Phase 3 with the export implementation, a signed-PDF policy, and a validator in CI if its licence fits D-016.
