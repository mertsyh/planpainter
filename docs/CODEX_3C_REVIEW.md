# Codex review — stage 3C so far (tasks 3.8, 3.9)

- **Date:** 2026-12-17. Codex CLI, read-only, static review (no tests run). Scope: layers and PNG/TIFF export (3.8), PDF overlay export (3.9).
- **Result:** 1 Critical, 6 High; all fixed. Backlog items listed at the end.

| ID | Finding | Fix |
|---|---|---|
| C1 | A junction at `exports/` pointing to `source/` lets an export overwrite the managed source PDF | `export_bytes` refuses a linked `exports/` and a linked target file; test with a real junction leaves the source untouched |
| H1 | Tracing a fragmented mask can need far more memory than the budget | `trace::edge_count` first; tracing is budgeted (96 B per edge) before allocating |
| H2 | Texture images of all pages bypass the budget | Images (counted twice for the writer's copy) and outline corners are held to what the budget leaves after each page's composition; too small a budget is an input error and writes nothing |
| H3 | A thin paint (no core pixels) could vanish and still pass | Per-paint presence check: of the pixels where a paint visibly changes the page, at least half must match; `paints_missing` must be 0 for `aligned` |
| H4 | Six decimals in the page transform misplace paint for a large `/UserUnit` | Transform coefficients written with twelve decimals |
| H5 | An annotation label could cover the walls of a narrow corridor | A label is drawn only if its whole box lies on its paint's visible pixels (normal size, else the smallest, else none) |
| H6 | PNG/TIFF composition undercounted live buffers | Budget counts the grey page, the composed image and the distance map; the grey page is freed before annotations |

**Also fixed from the backlog:** Windows device names (`nul`, `com1`, ...) refused as export stems; checked page-number and image-size arithmetic in the writer.

**Backlog (not fixed):**
- Verify that each added resource name maps to the expected category and object id (currently: the name exists in the page's ExtGState or XObject dictionary).
- Encryption: lopdf decrypts empty-password files but keeps `encryption_state`, which the writer already checks (`is_encrypted`); no change needed.
