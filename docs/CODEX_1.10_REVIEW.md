### High — Incorrect interpretation of light-ink measurements
**`spikes/pdfium-render/LAYERS_RESULTS.md:54–56`**, `src/layers.rs:177–183`, `src/render.rs:35–39`

The reported 77–85% is calculated among pixels with coverage ≥32, excluding lighter pixels entirely. Additionally, coverage measures inverse mean RGB intensity. Disabling path smoothing does not establish that line colour causes the observed failures.

**Fix:** State the actual denominator, record histogram counts and render flags, and classify line colour as a hypothesis pending controlled colour measurements.

### High — Largest-room metric excludes contained regions
**`spikes/pdfium-render/src/layers.rs:198–203`**, `spikes/vision/src/lib.rs:49–64`

Largest-room area uses only the root region’s own pixels, whereas anchor assignment and previews include its descendants. A thin enclosing ring can therefore report a tiny room despite containing a large interior. This undermines the leakage interpretation at `LAYERS_RESULTS.md:57,68`.

**Fix:** Sum retained region areas by `seg.root(id)` before computing the maximum. Recalculate the table and reassess the leakage conclusions.

### High — Anchor mapping silently assumes a zero-origin page
**`spikes/pdfium-render/src/layers.rs:145–147,204–214`**

The guard checks rotation and UserUnit but never verifies the claimed crop-origin assumption. A nonzero effective page origin silently shifts every anchor, potentially invalidating both anchor metrics. Whether this affects the private input remains unverified.

**Fix:** Use `insp.user_to_canonical(x, y)` before DPI scaling, or explicitly reject nonzero effective origins.

### High — Proxy improvements overstate segmentation accuracy
**`spikes/pdfium-render/LAYERS_RESULTS.md:54–64,74–81`**

The results cannot establish the dominant failure mode, that threshold 32 fixes most failures, or that 300 dpi brings no accuracy gain. At 200 dpi, lowering the threshold increases anchor hits from 52 to 76 while reducing distinct anchored rooms from 11 to 6. Merged rooms can improve both anchor hits and largest-room area. Furthermore, 150 dpi was never tested here. `spikes/vision/RESULTS.md:73–77` explicitly recognizes this limitation.

**Fix:** Restrict measured conclusions to observed proxy changes. Treat accuracy, failure dominance, closing harm and DPI sufficiency as hypotheses pending labelled evaluation of leakage, merges and splits.