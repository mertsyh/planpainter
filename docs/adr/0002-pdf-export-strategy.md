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
| Raster overlay (image + soft mask, Multiply) | Within 1/255 at the analysis grid; edges quantized when viewed at higher DPI; ~9× larger |
| Full page rasterization | Text lost (0/7), lines blur (40% ink kept at 2× DPI) |

## Decision

1. **Default: vector fills with ExtGState `/BM /Multiply`, written as an incremental update.**
   - Page contents become `[q] + original streams + [Q] + paint stream`. The isolation is mandatory: without it only 21% of the paint was correct on a "dirty state" input.
   - Paint geometry is the region outline in canonical page space, placed with `page_to_user` (ADR 0001).
   - The original bytes are an exact prefix of the output.
2. **Fallback: raster overlay** with a soft mask at the analysis grid, Multiply. Used when a region has no reliable vector outline.
3. **Last resort: full rasterization.** Only on explicit request. It must be reported in the export result, because it removes text and vector quality.
4. **Underlay is not offered.**
5. **Writer technology: lopdf `IncrementalDocument`** (MIT, pure Rust). It is already used for metadata (ADR 0001).
6. **Raster (PNG) export** uses the same Multiply semantics in 8-bit sRGB-encoded values, so the two exports agree (TR-09).

## Consequences

- **Benefits:** minimal file growth, text and vectors preserved, original bytes untouched, and robust to white fills and leftover graphics state.
- **Open risks:**
  - **Only PDFium has re-rendered the output.** Acrobat, pdf.js, macOS Preview and print paths are unverified. Multiply is standard PDF 1.4 transparency, but this check is required before the status is set to Accepted.
  - **Signed PDFs:** an incremental update keeps the signature valid only for the signed revision. A policy is needed: warn, refuse, or write a copy.
  - **Encrypted PDFs:** lopdf rejects incremental saves of still-encrypted input; that becomes a clear error.
  - **Existing transparency groups, annotations and object/xref streams** have not been tested.
  - **No PDF validator** (qpdf/veraPDF) has been run on the output yet.
- **Follow-up:** a viewer check in Phase 3 with the export implementation, a signed-PDF policy, and a validator in CI if its licence fits D-016.
