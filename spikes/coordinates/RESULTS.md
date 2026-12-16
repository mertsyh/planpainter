# Spike 0.5 — Typed coordinates and page geometry

- **Date:** 2026-12-16
- **Task:** `docs/TASKS.md` 0.5.
- **Inputs:** D-017, TR-24, 0.4 results (R2, R3, R4), and the Codex 0.4 review (F08).
- **Status of this code:** spike, but written as the prototype for the engine's geometry module (pure Rust, `unsafe` forbidden by the workspace lints).

## Review fixes (Codex, `docs/CODEX_0.5_REVIEW.md`)

- **Tiny UserUnit panic.** `Affine::inverse` no longer rejects small determinants; it rejects only singular or non-finite ones. A regression test covers UserUnit 1e-7.
- **Tile tests were circular.** A new test checks tile placement and the PDFium render matrix against hand-computed pixel positions, with a non-zero origin, Rotate 90 and UserUnit 2.
- **NaN false passes.** Every measured round-trip error must be finite, and the PDFium geometry check counts any non-finite difference as a mismatch.

## Question

Can one typed coordinate model:
- derive canonical page space (D-017) from the PDF alone;
- round-trip exactly between page, PDF user, raster and tile space;
- agree with the testkit ground truth and with PDFium on every rotation and box variant;
- make mixing spaces a compile error?

## What was built (`spikes/coordinates`)

- **`space`:** `Point<S>` and `Affine<From, To>` with marker spaces `Page`, `PdfUser`, `Raster` and `Tile`.
  - `then` composes only matching spaces; `inverse` flips them.
  - Two `compile_fail` doctests show that assigning a `Point<Page>` to `Point<Raster>`, or applying a `Page` transform to a `Raster` point, fails with `E0308`.
- **`geometry`:**
  - `UserRect`: any corner order is normalized, and empty or non-finite boxes are rejected.
  - `Rotation`: any multiple of 90 is accepted, including negative values and values ≥ 360; anything else is rejected.
  - `PageGeometry`: effective CropBox = (CropBox or MediaBox) ∩ MediaBox; UserUnit must be finite and > 0.
    - `user_to_page` is derived by composition: flip at the CropBox top-left, scale by UserUnit, then one clockwise quarter turn `(x, y) → (h − y, x)` per 90°.
    - This is a different derivation from the testkit's lookup table, so agreement between the two is meaningful.
  - `RasterGrid`: canvas = `round(size × dpi / 72)` with no fit scaling (0.4 R3); pixel (i, j) covers `[i, i+1)` and its centre is at `+0.5`; `pixel_at` uses floor.
  - `Window`: tiles share one global transform and differ only by an integer origin (CX-08). `pdfium_matrix` gives the 0.4 matrix render call (`k = UserUnit · dpi / 72`).
- **`pdf`:** reads every page's geometry with lopdf.
  - MediaBox, CropBox and Rotate are inherited up the page tree (depth-limited against cycles); UserUnit is not inherited.
  - Indirect objects are resolved.
  - Errors are per page, so one bad page does not hide the others.
- **`edge_cases`:** 7 hand-built PDFs (15 pages), written with lopdf:
  - `inherited-media-rotate`: MediaBox and Rotate inherited from the root page-tree node.
  - `inherited-crop-from-middle-node`: CropBox inherited from an intermediate node, and overridden on another page.
  - `crop-exceeds-media`: the CropBox extends past the MediaBox and must be clipped.
  - `reversed-corners-offset-origin`: box corners in reverse order, with a non-zero origin.
  - `rotate-negative-and-over-360`: Rotate values −90, 450 and −540.
  - `userunit-direct-indirect-not-inherited`: a direct value, an indirect value, and a value on the parent node that must not inherit.
  - `invalid-pages`: 4 invalid pages plus 1 valid one.

## Results

| Check | Result |
|---|---|
| Reader recovers the declared page setup of all 11 fixtures | Pass. Boxes are within 5·10⁻⁵ user units (see Finding 3); rotation and UserUnit are exact. |
| Composition matches the testkit's lookup table | Pass: 11 fixtures × 1000 points, < 10⁻⁹ pt. |
| Round trip page → user → page | Worst 1.3·10⁻¹³ pt |
| Round trip page → raster → page at 72, 150, 300, 600 and 96.5 dpi | Worst 2.5·10⁻¹³ pt |
| Round trip raster → tile → raster over every 2048-px tile | Worst 1.0·10⁻¹² px |
| User → page → raster → tile as one composed matrix equals the step-by-step result, and inverts | Pass, < 10⁻⁹ |
| Pixel-centre convention reproduces the ground-truth label maps | Pass: every pixel not within 10⁻⁶ pt of a polygon edge, for basic-two-rooms, apartment and apartment-combined (rot270 + CropBox + UserUnit 2) at 72 and 150 dpi. Canvas sizes are equal. |
| Edge-case PDFs resolve as specified | Pass: 11 valid pages match exactly; the 4 invalid pages are rejected. |
| Malformed bytes | An error, not a panic |
| **PDFium agrees with our reader** (`spike-pdfium-render geometry`) | **0 mismatches** on the 11 valid edge-case pages and all 11 fixtures: displayed size, effective box (within 10⁻³; PDFium stores boxes as f32) and rotation. |

## Findings

1. **D-017 is consistent end to end.** Four independent checks agree:
   - the testkit lookup table;
   - our composed derivation;
   - PDFium's geometry;
   - PDFium's render and text positions (0.4 R1, R7).

   Inheritance, CropBox clipping, reversed corners and Rotate normalization match PDFium exactly.
2. **PDFium silently "fixes" invalid pages; our reader rejects them.**

   | Invalid input | PDFium's behaviour |
   |---|---|
   | `/Rotate 45` | Treated as 0 |
   | `/UserUnit 0` | Irrelevant, since PDFium ignores UserUnit |
   | CropBox outside the MediaBox | A 0 × 0 page |
   | Degenerate MediaBox | Replaced by US Letter (612 × 792) |

   **Recommendation:** the engine rejects such pages with an explicit, per-page error (never guesses), and reports it in `inspect`. This needs a maintainer decision when the D-017 ADR is written (0.9).
3. **The fixture writer quantizes to 4 decimals.** Ground truth uses exact A-series sizes (for example 841.8897637…), while the PDF stores 841.8898. The deviation is ≤ 5·10⁻⁵ pt, about 4·10⁻⁴ px at 600 dpi. That is harmless, but tests must compare PDF-derived geometry with that tolerance rather than exactly.
4. **Canvas rounding is a separate, documented error.** The canvas can end up to 0.5 px short of, or past, the page edge. The scale is never adjusted to fit. Any consumer that needs the exact page edge uses page coordinates, not the canvas size.
5. **Typed spaces cost nothing at runtime.** Points and transforms are plain `f64`s with zero-sized markers, and the two compile-fail tests confirm that mixing spaces is caught.

## Limitations

- **Only box geometry was covered.** Annotations' own matrices, form XObject matrices, and the `/Matrix` of patterns are out of scope here; they belong to extraction work.
- **Vector path coordinates were not compared yet** (Codex F03). The transform for them is the one verified here; the comparison itself belongs to the vector-evidence work.
- **Synthetic PDFs only.**
- **The PDFium cross-check covers geometry, not rendering,** for the new edge-case PDFs.

## How to reproduce

```text
cargo test -p spike-coordinates                       # unit, integration, compile-fail tests
cargo build -p spike-pdfium-render --release
target/release/spike-pdfium-render geometry           # PDFium cross-check (needs the 0.4 DLL)
```
