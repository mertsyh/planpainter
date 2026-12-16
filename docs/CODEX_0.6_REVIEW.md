## Task 0.6 — Review of `faf4024`

### High — Soft-mask failure is invisible to the comparison
**`spikes/pdfium-render/src/export.rs:77–84, 203–214`**

Outside rooms, the RGB image is white. White is neutral under Multiply, so removing `/SMask` entirely would still produce the expected colours and zero spill. The comparison cannot establish that the soft-mask fallback works.

**Fix:** Use a conspicuous non-white RGB value beneath transparent pixels. Verify that the masked output passes and an otherwise identical unmasked control produces spill.

### High — Boundary exclusion hides measured alignment errors
**`spikes/pdfium-render/src/export.rs:309–312, 419` · `EXPORT_RESULTS.md:72, 91`**

The comparison excludes every pixel within two or four pixels of a label boundary. An overlay displaced within that band can pass. Independently comparing the saved white-background 150-dpi render against the intended result found **1,606 additional room-edge pixels** exceeding tolerance and **166 changed doorway pixels**. Whole-room accuracy is 99.911%, below the reported ≥99.98%.

**Fix:** Report boundary errors separately alongside core metrics, distinguish ignored doorways, and qualify the alignment and zero-spill conclusions accordingly.

### High — Pixel-exact raster overlay claim contradicts measurements
**`spikes/pdfium-render/src/export.rs:320–332` · `EXPORT_RESULTS.md:82`**

`paint_ok = 1.0` permits errors up to six intensity levels per channel. The saved `export.json` reports nonzero mean absolute error for every raster-overlay run. The white-background 150-dpi PNG differs from the intended result at **46,366 pixels**, by up to one intensity level.

**Fix:** Report maximum channel error and exact mismatch count. Replace “pixel-exact” with “within the measured tolerance” unless exact equality is demonstrated.