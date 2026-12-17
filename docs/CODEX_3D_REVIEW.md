## Review — Tasks 3.10 and 3.11

**0 Critical, 5 High findings.**

### H1 — Quality verdict evaluates different layers from the exported image
`apps/planpaint-cli/src/paint.rs:401–411` · `crates/planpaint/src/quality.rs:192`

Export with `--layers solid` removes the drawing and its linework. Quality recomposes with `Layers::default()`, restoring the drawing, and can report `safe: true`. Annotations are also excluded from validation.

**Fix:** Measure the actual exported composition with its selected layers. Mark line preservation as inapplicable when the drawing is deliberately hidden.

### H2 — Concurrent edits can invalidate the export verdict
`apps/planpaint-cli/src/paint.rs:410–411,439–446` · `crates/planpaint/src/quality.rs:190`

The CLI writes revision R, then independently reloads history for quality validation. Another writer can undo a problematic paint between those calls. The exported image retains the problem while the report certifies revision R+1 as safe.

**Fix:** Produce the image, legend and quality report from one history snapshot. Complete validation before publishing the file.

### H3 — Raster export exceeds the memory budget
`apps/planpaint-cli/src/paint.rs:401–417` · `crates/planpaint/src/quality.rs:192–196` · `crates/planpaint/src/paint.rs:709–716`

The exported RGB image remains alive while quality receives the entire budget again. For 100 million pixels, quality's grid, grey render and RGB output require 800 MB, alongside 300 MB retained by the CLI. Their combined allocation exceeds the default 1 GiB budget before textures.

**Fix:** Measure during the original composition, reusing its buffers. Otherwise deduct retained allocations from the second pass's budget.

### H4 — Linework can disappear while quality reports safe
`crates/planpaint/src/quality.rs:127–150,161–167`

An opaque black fill surrounding black linework makes the lines indistinguishable from the floor. No dark pixel gets lighter, so the darkness ratio can remain perfect and `safe` stays true. The warning also assumes Multiply even though Normal blending is supported.

**Fix:** Measure local ink-to-background contrast before and after composition. Flag substantial contrast collapse and make warnings blend-aware.

### H5 — Explicit PDF page selection silently exports the entire document
`apps/planpaint-cli/src/paint.rs:339–353,361`

`--format pdf --page 1` passes validation because page 1 becomes zero, indistinguishable from the omitted default. A user intending to distribute only the first sheet can inadvertently disclose every other sheet.

**Fix:** Preserve whether `--page` was supplied and reject every explicit page option for PDF. Add a regression test for `--page 1`.

---

Read-only static review only. No Git commands, tests or file modifications were performed.
## Resolution (2026-12-17)

- **H1, H2, H3 fixed:** the quality report is measured inside `compose_layers` on the exported image itself, with its layers and labels, from the same history snapshot and the buffers already held (no second composition). `Composition::quality`; `Engine::quality` is the default-layer composition's report. With the drawing hidden the report says `drawing: false` and warns that lines were not checked.
- **H4 fixed:** per-paint `line_contrast` (floor minus lines, on and bordering the paint, after over before). Below 0.35 a warning, below 0.1 not safe (raised to 0.2 in task 4.6: a `#303030` floor kept 11 %). On the real plan light solids keep 41–59 % (grey CAD lines), the dark test texture 0 % and is flagged. Warnings no longer assume Multiply. Report version `planpaint/quality/2`.
- **H5 fixed:** `--format pdf` with any `--page` (including `--page 1`) is a usage error; regression test added.
