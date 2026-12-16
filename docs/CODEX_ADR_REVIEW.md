## High — Export can bypass protection and mask corrections

**`docs/adr/0002-pdf-export-strategy.md:27–29`**

Export uses the region outline whenever available. ADR 0003:39–43,47 requires replayed mask corrections, child-selection policies, exclusions and protection precedence. A valid region outline can exist alongside a later exclusion, causing export to repaint excluded areas. Spike 0.6 tested ground-truth polygons only (`EXPORT_RESULTS.md:125`).

**Fix:** Define a shared effective paint area derived from replayed operations and protection rules. Permit vector export only when it represents that area faithfully. Otherwise use the corrected raster mask.

## High — Raster fallback accuracy is overstated

**`docs/adr/0002-pdf-export-strategy.md:20,29`**

The stated 1/255 accuracy applies to room-core pixels. On the rotated, cropped UserUnit fixture, **3,126 edge pixels exceeded 6/255 and 166 doorway pixels changed**, even at the analysis DPI (`spikes/pdfium-render/EXPORT_RESULTS.md:76,97–102`). This directly affects mask-based protection and exclusion accuracy.

**Fix:** Qualify the accuracy claim by pixel class. Require rotated-mask registration and protected-area regression tests before accepting the fallback.

## High — PNG/PDF agreement is unsupported

**`docs/adr/0002-pdf-export-strategy.md:33`**

Shared Multiply semantics do not guarantee matching output. Spike 0.6 measured channel errors of **71–72/255** on anti-aliased text and linework because PDFium blends partial coverage differently from multiplying rendered pixels (`spikes/pdfium-render/EXPORT_RESULTS.md:92`). ADR 0004:47 already prescribes class-specific export tolerances.

**Fix:** Define 8-bit sRGB Multiply as the reference composition. Specify measurable PDF/PNG agreement criteria separately for interiors, ink, boundaries, doorways and protected areas.

## High — Render accuracy is conflated with text-anchor accuracy

**`docs/adr/0001-canonical-coordinate-system.md:54–59`**

The reported `0.0000 pt` applies to first-glyph origins. Raster edge measurements showed −0.333 px at 150 DPI, and the independent review found insufficient evidence for a universal displacement bound (`docs/CODEX_0.4_RESULTS_REVIEW.md:29–35,54–62`). Treating rendered geometry as exact risks invalid alignment and protection guarantees.

**Fix:** Separate mathematical round-trip precision, PDFium metadata agreement, text-anchor accuracy and measured raster coverage. Explicitly leave general raster displacement bounds unverified.