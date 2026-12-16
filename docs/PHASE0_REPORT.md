# Phase 0 report — Architecture validation

- **Date:** 2026-12-16
- **Scope:** tasks 0.1–0.10 in `docs/TASKS.md`.
- **Inputs:** `docs/TECHNICAL_REVIEW.md` (TR-xx), the spike reports, and the independent Codex reviews (`docs/CODEX_*.md`).
- **Purpose:** this report summarizes what was validated, what was corrected, and what Phase 1 inherits. The details live in the linked files.

## 1. What was validated

| Risk (from the technical review) | Evidence | Result |
|---|---|---|
| Fixture truth independent of PDF quirks (TR-08) | `planpaint-testkit`: 11 fixtures, 21 tests | Synthetic PDFs plus exact label maps. Generated, not committed, licence-free. |
| PDFium fidelity, rotation, CropBox, OCG (TR-12) | 0.4 R1 | Correct on all 11 fixtures in matrix mode; `/Rotate` is clockwise. |
| `/UserUnit` (CX-05) | 0.4 R2, 0.5 | PDFium ignores it. The engine reads it with lopdf, and the render then matches exactly. |
| Coordinate model (TR-24) | 0.5: four independent checks | Round trips < 10⁻¹²; PDFium shows 0 geometry mismatches on 22 pages; typed spaces are enforced at compile time. |
| Memory on A0 sheets (TR-15) | 0.4 R5, R6 | A whole A0 at 600 dpi cannot be one bitmap. Tiled rendering stays at ~30 MiB peak. |
| Tiling determinism (CX-08) | 0.4 R4, corrected | Repeatable for a fixed profile. Whole ≠ tiled, so the tile grid is part of the render profile. |
| Text and vector extraction (TR-01) | 0.4 R7 | Text anchors exact. Paths only counted, not compared. Hidden OCG content is still extracted. |
| PDF export (TR-22) | 0.6, corrected | The Multiply overlay as an incremental update with `q/Q` isolation is correct on every input. Underlay fails on white fills. |
| Rust-native vision (D-014, TR-03, TR-04) | 0.7, corrected | Clean rooms reach IoU 0.96–0.98. Hatching and non-boundary lines fragment rooms. Openings merge rooms. Closing did not help. |
| Quality metrics (TR-08, TR-17) | 0.8 `QUALITY_METRICS.md` | Definitions, golden-file rules and profile identity specified. |

## 2. Decisions

- **Accepted:**
  - D-010: MIT OR Apache-2.0.
  - D-012: Windows x64 first.
  - D-017 sub-decision: invalid pages are rejected explicitly.
  - Already accepted earlier: D-007, D-014, D-016, D-022, D-023, D-025.
- **Proposed, with ADRs** (awaiting maintainer review):
  - 0001 coordinates (D-017);
  - 0002 export (D-018);
  - 0003 project, region and history model (D-019);
  - 0004 execution model (D-020);
  - 0005 crates (D-021).
- **Proposed, not yet acceptable:** D-013 (PDFium). Kept Proposed by the maintainer until:
  1. the binding's Windows `c_ulong` length mismatch is fixed or avoided (Codex F01);
  2. path coordinates are verified against canonical geometry;
  3. a real floor plan has been tested.
- **Deferred:** D-009 (GUI). Phase 6.

## 3. Corrections made by independent review

Codex CLI reviewed every spike, read-only. Each review found real problems, and every one was fixed or the claim withdrawn:

| Spike | Problems found and fixed |
|---|---|
| 0.4 | The benchmark ran the rejected render mode; R3, R4, R5 and R7 were overstated; the binding length signature (still open) |
| 0.5 | Panic on a tiny UserUnit; circular tile tests; NaN false passes |
| 0.6 | Metrics hid edge and doorway errors; "pixel-exact" claim; the soft-mask test could not fail |
| 0.7 | Containment rejected thin rings; the merge metric missed leaks; real-drawing conclusions stated as measurements |

**Lesson kept for Phase 1:** every metric needs a negative control that must fail, and every report separates measured, qualitative and hypothesis.

## 4. What Phase 1 inherits

- **Prototypes to promote, not copy wholesale:**
  - `spikes/coordinates` → `planpaint-domain` (typed geometry, `PageGeometry`) plus the PDF adapter (lopdf reader);
  - the FFI layer of `spikes/pdfium-render` → `planpaint-pdf-pdfium`, behind one worker thread (ADR 0004).
- **Rules:**
  - render with `FPDF_RenderPageBitmapWithMatrix` and `k = UserUnit · dpi / 72`;
  - the render profile includes the tile grid;
  - a whole page is rendered as one bitmap only under a memory budget, otherwise in tiles;
  - export writes `[q] + original + [Q] + paint`.
- **Open technical risks, in priority order:**
  1. **Real drawings.** Task 1.10 (`spikes/pdfium-render/LAYERS_RESULTS.md`) indicates that light CAD ink (most drawn pixels are mid-grey) leaves rooms unenclosed at the 50% threshold. A low threshold encloses them qualitatively, but its accuracy needs labelled truth. CAD layers are unreliable as automatic evidence. Remaining: stair, parapet and detail fragments (cell merging), and labelled truth on real plans.
  2. **The D-013 blockers** above.
  3. **Export only verified in PDFium.** Check Acrobat, pdf.js and Preview, and decide a signed-PDF policy (ADR 0002).
  4. **Barriers and cell merging** (TR-03, TR-04) are needed for door gaps and fragmented rooms. They belong to the region model (ADR 0003) from the start.

## 5. Process notes

- **Workflow:** Claude implements; Codex CLI runs read-only for reviews and parallel drafts (the 0.8 proposal, ADRs 0003 and 0004); the maintainer pushes and makes decisions. This roughly halved turnaround from task 0.6 on.
- **Private plans:** they live in `testpdfs/` (git-ignored). Only aggregate numbers and qualitative notes about them appear in committed files.
