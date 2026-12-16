# Spike 0.4 — PDFium rendering, inspection, extraction, and measurement

- **Date:** 2026-12-16
- **Task:** `docs/TASKS.md` 0.4. Input: `docs/TECHNICAL_REVIEW.md` (TR-12, TR-15, TR-22–24) and `docs/CODEX_PDFIUM_REVIEW.md` (CX-01–CX-12).
- **Status of this code:** throwaway (see `spikes/README.md`). Conclusions feed D-013, D-017, D-026 and task 0.5.

## Corrections after independent review (2026-12-16)

`docs/CODEX_0.4_RESULTS_REVIEW.md` (F01–F10) found errors in this report. Where the text below disagrees with this section, this section wins.

- **F02 — R6 measured the wrong mode.** The benchmark driver defaulted to the rejected `matrix-comp` mode. It now passes `--render matrix`. Codex reran all 20 cells in `matrix` mode (table in its review): the memory figures are essentially unchanged, and render times are 0–10% higher. The R6 conclusions on memory stand.
- **F04 — R4 is overstated.** A3/150 tiled matches whole exactly (2 tiles), so the claim that every multi-tile cell differs was wrong (8 of 9 comparable pairs differ). Up to 29 of 50 large differences lie near seams. The pixel deltas measure coverage, not displacement, so **"≤ 1 px" is not measured**. The cause is unproven. What stands: record the full tile profile (whole/tiled, origin, core, halo) and never assume whole = tiled.
- **F05 — R3's "< 0.5 px" is a hypothesis.** It rests on four exterior crossings per case, all at the same sub-pixel phase. Matrix is still the preferred path, and `matrix-comp` is still rejected.
- **F03 — R7 verified text anchors and object counts, not path coordinates.** "Exact geometry" applies to text origins only.
- **F09 — R5's cause is not established.** The single bitmap failed at 2.23 GB. The "2³¹" limit is a guess. Conclusion: budget conservatively and fall back to tiles.
- **F01 — binding signature mismatch.** pdfium-render 0.9.7's dynamic binding declares `FPDF_LoadMemDocument64`'s length as `c_ulong`, which is 32 bits on Windows x64, while PDFium takes `size_t`. Inputs ≥ 4 GiB would be truncated. This must be fixed or avoided before production use.
- **F06 — FFI gaps (spike only).** Do not ignore `FPDFBitmap_FillRect` failures, and exactly one owner of the PDFium library must exist.
- **D-013 stays PROPOSED** (direction approved). Acceptance needs F01 resolved, path-coordinate checks, and representative real CAD plans.

## Question

Can PDFium, loaded through `pdfium-render`, render and inspect architectural plan PDFs accurately enough (rotation, CropBox, UserUnit, optional content), at bounded memory for A0 sheets, with usable vector/text extraction, on Windows?

## Setup

| Item | Value |
|---|---|
| PDFium build | `bblanchon/pdfium-binaries` release `chromium/8179`, asset `pdfium-win-x64.tgz` (non-V8, non-XFA; `args.gn`: `pdf_enable_v8=false`, `pdf_enable_xfa=false`, `is_debug=false`) |
| Archive SHA-256 | `836a77c9053f624839c66010cddea7b675628a36b8831d2330178bb169d241b6` (matches the digest GitHub publishes for the asset) |
| `bin/pdfium.dll` SHA-256 | `b9324fe77556753e24443b8ff1d03b39a3aa01ccd6e56e7debb82922438e8965` |
| Location | `%LOCALAPPDATA%\planpaint-dev\pdfium\chromium-8179\` — outside the repository, not committed. Loaded by absolute path only (`PLANPAINT_PDFIUM_DLL` overrides). Archive checked for absolute/`..` paths before extraction. |
| Binding | `pdfium-render =0.9.7`, `default-features = false`, features `pdfium_8179`, `thread_safe`. 8179 is the newest API version this binding supports (`pdfium_latest = pdfium_8179`); `chromium/8206` exists but is not yet supported by the binding. |
| Other spike deps | `lopdf 0.48` (MIT, `default-features = false`): read `/UserUnit`, which PDFium cannot expose. `windows-sys` (MIT/Apache): peak-memory counters. `png`, `serde`, `serde_json`: output. All permissive (D-016). |
| Bundled native licences | `LICENSE` + `licenses/`: abseil, agg23, dragonbox, fast_float, freetype, harfbuzz, highway, icu, lcms, libjpeg_turbo, libopenjpeg, libpng, llvm-libc, pdfium, simdutf, zlib. No copyleft-only component listed; FreeType is dual FTL/GPL (FTL applies). A full notice review is still required before any redistribution (CX-04). |
| Machine | Intel i9-13900HX (24 cores / 32 threads), 31.7 GiB RAM, Windows 11 Pro build 26300, release build, rustc 1.100.1 |
| Render calls | Raw C API through the binding: `FPDF_RenderPageBitmapWithMatrix` (and `FPDF_RenderPageBitmap` for comparison), flags `0` (anti-aliased, no annotations, no LCD text), bitmap cleared to white. The high-level `PdfRenderConfig` was not used because it computes scales in `f32` and fits to the requested size. |

Reproduce from the repository root:

```text
cargo build -p spike-pdfium-render --release
target/release/spike-pdfium-render fixtures   # fidelity gate, 11 fixtures × 72/150 dpi × 3 render modes
target/release/spike-pdfium-render tiles      # whole vs tiled equality
target/release/spike-pdfium-render extract    # path/text extraction
target/release/spike-pdfium-render bench --reps 3
```

Raw outputs land in `target/spike-0.4/` (`fixtures.json`, `tiles.json`, `extract.json`, `bench.json`, `renders/*.png`).

## Method

**Inspection never reads fixture truth.** Page size, rotation, and boxes come from PDFium. `/UserUnit` comes from lopdf. The expected canvas is `round(width × UserUnit × dpi / 72)` from those values, and is then compared with the truth dimensions.

**Comparison against ground truth (per CX-06).** The label map is semantic: floors continue under furniture, text, and hatches. So geometry is scored on a *walls-only control* rendered from the same scene and page setup, with furniture, hatches, text, and door swings removed:
- outer wall edges: the 50% coverage crossing is interpolated between pixel centres and compared with `x · dpi / 72`;
- wall interior (3×3 all-wall) must be dark; clear areas (no wall or opening within 1 px) must be white;
- wall IoU (coverage ≥ 50% vs wall label), with openings excluded.

Full scenes are compared with the `apartment` base render at the same DPI and mode. Furniture visibility is probed on the sofa's top edge.

**Render modes compared.**
- `fit`: `FPDF_RenderPageBitmap` scaled to the rounded canvas.
- `matrix`: `FPDF_RenderPageBitmapWithMatrix` with `k = UserUnit · dpi / 72`.
- `matrix-comp`: a hypothesis that PDFium's base display rectangle is truncated to whole units, compensated by `W / floor(W)`.

**Measurement.** Every measurement runs in a fresh child process. Peak working set and peak commit come from `GetProcessMemoryInfo`, read at the end of the child. 3 repetitions per cell. Rendered pixels are consumed by hashing 2048-px blocks of BGR bytes; there is no full-page copy.

Test content:
- A3, A1, A0 sheets with the apartment drawing repeated on a grid (1, 4, 9 copies);
- `A1-dense`: the same plus 0.5 pt hatching in every room (36 076 path segments).

## Results

### R1 — Rotation, CropBox, white background, OCG: correct (all 11 fixtures)

In `matrix` mode, every apartment variant renders the same as the base: mean |Δ| ≤ 0.012 ‰ (rot180/rot270 differ by a few anti-aliased pixels). That covers rot90, rot180, rot270, cropbox, userunit2, white-bg, ocg-visible, and combined (rot270 + CropBox + UserUnit 2 + white background + OCG).

- **`/Rotate` is clockwise,** as the testkit assumed. A wrong sign would have produced large differences.
- **The CropBox is honoured.** The marker outside the CropBox never appears: clear-area white ratio = 1.0000 everywhere.
- **OCG default view is honoured.** Sofa probe: visible 0.50 / 1.00 (72 / 150 dpi), hidden 0.00.
- Walls-only control in `matrix` mode: interior dark ratio 1.0000 and clear white ratio 1.0000 in all 22 cases. Wall IoU is 1.0000 at 72 dpi and 0.988 at 150 dpi (see R3).

### R2 — `/UserUnit` is ignored by PDFium (confirms CX-05, Critical)

For `apartment-userunit2`:
- PDFium reports 595.276 × 420.945, the raw user units.
- Without UserUnit the canvas would be 1240 × 877 at 150 dpi instead of the true 2480 × 1754.
- With UserUnit read by lopdf and applied in the render matrix, the render matches the base pixel for pixel (mean |Δ| = 0.000).

**Conclusion:** the engine must read `/UserUnit` itself and include it in the canonical transform. D-017's convention is correct as written.

### R3 — Use the matrix path with the exact scale; PDFium snaps fill edges to the pixel grid

| Mode | 72 dpi edge error | 150 dpi edge error | Scale error |
|---|---|---|---|
| `matrix` | 0.000 px | −0.333 px (uniform) | 0 |
| `fit` | right/bottom edge +1 px | −0.333 px | up to 1.7·10⁻³ (stretches to the rounded canvas) |
| `matrix-comp` | +1 to +2 px | up to +3.7 px | up to 3.3·10⁻³; breaks UserUnit pages |

- The `matrix-comp` hypothesis is **rejected**: PDFium's base display transform is exact, not truncated.
- `fit` introduces a scale error equal to the canvas rounding, as CX-06 predicted.
- The uniform −0.333 px at 150 dpi is pixel-grid snapping. The wall at x = 100 pt maps to 208.33 px and PDFium places the edge at 208. Every edge observed was snapped to an integer pixel boundary, so the boundary uncertainty is **< 0.5 px**, independent of position. This is the only reason wall IoU is below 1 at 150 dpi.

**Conclusion:** render with `FPDF_RenderPageBitmapWithMatrix` and `k = UserUnit · dpi / 72`. Treat ±0.5 px as the renderer's boundary tolerance.

### R4 — Tiled rendering is not bit-identical to whole-page rendering (new finding)

Whole page vs stitched tiles (`apartment`, `apartment-combined`, 150/300 dpi, cores 256 and 1000 px, halo 0 or 16 px):
- **Most differences are anti-aliasing noise:** 2 400–21 000 pixels differ by ≤ 2/255.
- **Up to 82 pixels in 17.4 M** (300 dpi, core 256) differ by more than 25% (max 134/255). These are single-pixel flips of snapped fill edges.
- **The flips come from the window offset, not from clipping:**
  - a 16 px halo changes nothing;
  - most flips are not at tile seams;
  - they come and go with the tile grid.

  The likely cause is `f32` precision in PDFium's device transform when the translation changes. A snapped edge near a half-pixel then rounds differently.
- **Benchmark hashes agree:** for every multi-tile cell, whole ≠ tiled ("MODE"), while repetitions of the same mode are always identical.

**Conclusion:**
- Output is deterministic for a fixed render profile that includes the tile grid (origin and size).
- Whole and tiled outputs may differ by single-pixel edge flips (≤ 1 px, rare).
- The tile grid must be part of the recorded render profile (D-019/D-020).
- Comparisons between profiles need a ±1 px edge tolerance.
- Overlap or halo does not fix this, so tiles can be rendered without halo.

### R5 — Bitmap size limit: A0 at 600 dpi cannot be rendered as one bitmap (confirms CX-09)

`FPDFBitmap_Create(28087 × 19866)` (2 231 905 368 bytes) returned null in all 3 repetitions. The machine had > 7 GiB free, so the limit is PDFium's, not the OS's. The working limit is therefore ≈ 2³¹ bytes (signed 32-bit), not 2³². A0 at 300 dpi (558 MB) and A1 at 600 dpi (1.11 GB) work as whole pages.

### R6 — Memory and time

Medians of 3 fresh-process runs. Peak values are the maximum of the 3 runs.

| Sheet | dpi | Pixels | Mode | Render ms | Peak WS MiB | Peak commit MiB |
|---|---:|---|---|---:|---:|---:|
| A3 | 150 | 2480×1754 | whole / tiled | 28 / 28 | 29 / 26 | 21 / 18 |
| A3 | 300 | 4961×3508 | whole / tiled | 106 / 102 | 80 / 28 | 73 / 20 |
| A3 | 600 | 9921×7016 | whole / tiled | 386 / 392 | 283 / 30 | 275 / 22 |
| A1 | 150 | 4967×3508 | whole / tiled | 110 / 109 | 79 / 29 | 72 / 21 |
| A1 | 300 | 9933×7016 | whole / tiled | 395 / 409 | 280 / 30 | 273 / 22 |
| A1 | 600 | 19866×14031 | whole / tiled | 1765 / 1604 | 1081 / 30 | 1075 / 22 |
| A0 | 150 | 7022×4967 | whole / tiled | 213 / 221 | 146 / 29 | 138 / 21 |
| A0 | 300 | 14043×9933 | whole / tiled | 813 / 820 | 547 / 30 | 540 / 22 |
| A0 | 600 | 28087×19866 | whole / tiled | **fails** / 3159 | — / 30 | — / 22 |
| A1 dense (36k segments) | 300 | 9933×7016 | whole / tiled | 4321 / 5503 | 377 / 117 | 371 / 110 |

- **Whole-page peak ≈ bitmap size (4 B/px) + ~8 MiB.** Tiled peak is **flat at ~30 MiB** for these sheets, whatever the size or DPI. Tiling bounds memory as intended.
- **Speed: throughput ≈ 170–180 MP/s** on simple content, single-threaded, for both modes.
- **Cost of tiling on dense vectors:** for `A1-dense`, tiled is 27% slower (5.5 s vs 4.3 s). Each of the 20 tiles re-traverses all 36k segments, so tiling costs scale with *tiles × content complexity*. Larger tiles reduce this. Peak memory also rises to 117 MiB with dense content, because of path data and rasteriser state, not the bitmap.
- **Fixed costs:**
  - library load ≈ 7–9 ms per process;
  - lopdf UserUnit read ≈ 0.5 ms (1.4 ms on the 0.57 MB dense PDF);
  - page load ≤ 11 ms.
- **Determinism:** repetitions always produced identical block hashes (same build, same machine).

### R7 — Extraction: exact text anchors (paths only counted), but extraction ≠ visibility (confirms CX-11)

For every apartment variant:
- all 7 labels are found in the extracted text, including `A=12.5 m2` and `9.00 m`;
- font sizes are correct;
- first-glyph origins, mapped to canonical space with the inspected transform (effective box, rotation, lopdf UserUnit), match the truth baseline with **0.0000 pt** error, across rot90/180/270, CropBox, and UserUnit 2.

This independently confirms the D-017 transform in both directions: render and extraction.

- **Objects:**
  - 30 path objects / 199 segments for the base plan;
  - +1 path for the CropBox marker or the white background;
  - 36 076 segments on the dense sheet.
- **Text runs:** PDFium joins them with `\r\n` between text objects.
- **Hidden layer:** with the furniture layer hidden, extraction still reports the same 30 paths. Extracted geometry must be filtered by optional-content state before it is used as boundary evidence (D-022).

## Conclusions for decisions

| Decision | Evidence | Recommendation |
|---|---|---|
| D-013 (PDF implementation) | R1–R7: correct on every fixture variant, deterministic, bounded memory with tiling, exact extraction, permissive licences | Ready for the maintainer to move to **ACCEPTED** for render/inspect/extract, with these conditions: pinned binary + binding pair; explicit DLL path; UserUnit read separately; matrix render path. Distribution and notices (CX-03/CX-04) remain Phase 5 work. |
| D-017 (coordinates) | R1, R2, R7 confirm the convention, the clockwise `/Rotate`, and the UserUnit handling against a real renderer | Write the ADR (task 0.5) on this basis. |
| D-026 (analysis DPI) | R6: A0 at 300 dpi whole = 547 MiB; A0 at 600 dpi needs tiling | Analysis at ≤ 300 dpi on whole pages is affordable; output at 600 dpi needs tiling. Decide in 0.7. |
| New: render profile | R4 | The render profile must record the tile grid (origin, size). Cross-profile comparisons need a ±1 px edge tolerance. |
| New: UserUnit reader | R2 | The engine needs a small, read-only PDF object reader alongside PDFium (lopdf is adequate). Record as part of D-013. |

## Limitations

- **Synthetic content only.** No real CAD exports, outlined fonts, transparency, images, CMYK, or annotations; CX-01's real-plan comparison is still open and needs private plans. Fonts are the non-embedded base-14 Helvetica, rendered with PDFium's built-in substitute.
- **One machine, one build.** No cross-host or cross-build determinism check. Times are warm-cache (OS file cache), fresh process.
- **Unexplored inputs and APIs:**
  - inherited boxes, missing CropBox, and indirect `/UserUnit` are not in the fixtures;
  - progressive rendering and cancellation inside a page render (`FPDF_RenderPageBitmapWithMatrix` is not interruptible) were not explored;
  - the `thread_safe` feature was enabled but not stress-tested from multiple threads.
- **No checksum check in code.** The DLL hash was verified manually, not on every load.
