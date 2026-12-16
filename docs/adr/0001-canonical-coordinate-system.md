# ADR 0001: Canonical coordinate system

- Status: Proposed
- Date: 2026-12-16
- Decision owners: maintainer
- Decision: D-017. Evidence: spikes 0.4 (R1, R2, R7), 0.5, 0.6. See TR-24.

## Context

Every geometric value has to be expressed in one shared coordinate space:
- region outlines and masks;
- barriers, paint operations and text evidence;
- export placement;
- GUI and agent clicks.

PDF pages complicate this. They have MediaBox and CropBox with arbitrary origins, `/Rotate`, `/UserUnit`, and inherited page-tree attributes. PDFium resolves boxes and rotation but **ignores `/UserUnit`** (0.4 R2). Mixing spaces silently is the most common class of geometry bug.

## Options

1. **Canonical page space:** the displayed page in points × UserUnit, y-down, CropBox-relative.
2. **PDF user space** as canonical: y-up, origin and rotation vary per page, and the rotation would leak into every consumer.
3. **Raster pixel space at an analysis DPI:** resolution-dependent, so it breaks D-026 (analysis DPI ≠ output DPI).
4. **Untyped `[f64; 2]` with conventions in documentation:** cheapest, but the spikes show the conventions are easy to get wrong (the clockwise `/Rotate`, UserUnit).

## Decision

**Option 1, with typed spaces in Rust.**

- **Canonical page space** is the displayed page after `/Rotate`, relative to the effective CropBox. The origin is top-left, y points down, units are PDF points × UserUnit, and values are `f64`.
- **Effective CropBox** is (CropBox, or MediaBox if absent) ∩ MediaBox:
  - corner order in the file is normalized;
  - MediaBox, CropBox and Rotate are inherited through the page tree;
  - UserUnit is not inherited.
- **`/Rotate`** is clockwise and accepts any multiple of 90, including negative values and values ≥ 360.
- **Transforms:**
  - `user_to_page` = flip at the CropBox top-left, scale by UserUnit, then one clockwise quarter turn `(x, y) → (h − y, x)` per 90°. `page_to_user` is its inverse, which export uses.
  - `page_to_raster` = scale `dpi / 72` with no fit adjustment. The canvas is `round(size · dpi / 72)`, so it can fall short of or run past the page edge by < 0.5 px.
  - A pixel `(i, j)` covers `[i, i+1) × [j, j+1)` and has its centre at `(i + 0.5, j + 0.5)`.
  - A tile is the raster shifted by an integer origin; all tiles share one transform.
  - The PDFium render matrix is `[k, 0, 0, k, −x0, −y0]` with `k = UserUnit · dpi / 72`.
- **Types:** `Point<S>` and `Affine<From, To>` with marker spaces `Page`, `PdfUser`, `Raster` and `Tile`.
  - Composition only type-checks when the spaces match.
  - Mixing spaces is a compile error, verified by compile-fail tests.
  - Serialized geometry always declares its space (TR-10h).
- **Reading UserUnit:** the engine reads `/UserUnit` (and the boxes) itself with a small read-only PDF object reader (lopdf), and cross-checks against PDFium.
- **Invalid pages:**
  - Cases: a Rotate value that is not a multiple of 90, a non-positive or non-finite UserUnit, an empty box, or a CropBox outside the MediaBox.
  - **Accepted by the maintainer, 2026-12-16:** reject the page with an explicit per-page error.
  - PDFium instead silently treats Rotate 45 as 0, makes a 0 × 0 page, or substitutes US Letter (0.5 finding 2). Silent correction could paint at a wrong scale.

## Consequences

- **Benefits:**
  - The evidence comes in four kinds, each with its own precision:
    - **Mathematical:** the composed derivation equals the testkit table, and round trips are < 10⁻¹² pt.
    - **Metadata:** PDFium reports the same boxes, size and rotation (0 mismatches on 22 pages).
    - **Text anchors:** first-glyph origins map with 0.0000 pt error (0.4 R7).
    - **Raster coverage:** rendered fill edges were snapped to whole pixels, for example −0.333 px at 150 dpi (0.4 R3). **No general raster displacement bound is established.** Alignment and protection guarantees must therefore be stated in pixels at a given DPI, with a measured tolerance, not as exact.
  - Typed spaces cost nothing at runtime.
- **Trade-offs:**
  - A second PDF parser (lopdf) is needed for metadata; that adds a dependency and the risk of the two parsers disagreeing on malformed files. Mitigation: cross-check page count and boxes with PDFium, and fail if they disagree.
  - Canvas rounding is a documented, separate error source.
- **Follow-up:**
  - Move `spikes/coordinates` into `planpaint-domain` (types, `PageGeometry`) and the PDF adapter (reader) in Phase 1.
  - Form XObject, annotation and pattern matrices are out of scope here and belong to vector-evidence extraction.
