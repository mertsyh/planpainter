# Codex review — stage 2C (2.5–2.6) and 2B fixes

Read-only review by Codex CLI; Critical/High only. Fixes: see TASKS.md, "2C review fixes".

**8 High findings. No Critical findings.**

1. **High — `crates/planpaint-vision/src/lib.rs:209–240`** — Reversing `(1,1)→(2,2)` at 72 DPI draws `(2,1)` instead of `(1,2)`, despite identical canonical identities. Clipping also reconstructs `-0.01→2.0` as `1.9999999999999998`, losing the endpoint cell. Canonicalize direction before clipping and preserve unclipped endpoints exactly.

2. **High — `crates/planpaint-vision/src/edit.rs:217–259`** — An ink-separated child already forms another connected component. A short cut that leaves its parent connected therefore succeeds instead of returning `NotSplit`. The synthetic test uses touching parent/child pixels, masking this failure. Compare connectivity before and after cutting and associate unaffected children with their resulting parent parts.

3. **High — `crates/planpaint-vision/src/edit.rs:151–172,282–296`** — Merge performs quadratic selection checks and scans selected IDs per pixel. Split rescans the entire bounding box per part. A 100-million-pixel comb cut into 5,000 parts requires 500 billion pixel checks. Precompute membership and accumulate component bounds in one pass.

4. **High — `crates/planpaint-store-fs/src/analysis.rs:405,435,572`** — Default `serde_json` float parsing can turn `7.4399999999999995` into `7.44`. A legitimate 150-DPI pixel-centre coordinate consequently saves successfully but fails reload against its binary identity. Enable `float_roundtrip` or persist coordinate bits losslessly.

5. **High — `crates/planpaint-store-fs/src/analysis.rs:415–439,600–615`** — Changing the encoded page or parameters while preserving canvas dimensions passes verification. The digest is recomputed without comparison to a stored digest, and loading accepts another project's analysis. Persist and verify the identity digest and check the project source on load.

6. **High — `crates/planpaint-domain/src/render.rs:90–101`, `crates/planpaint-store-fs/src/analysis.rs:195–202,265–267`** — The supposedly strict parser accepts width zero and height `u32::MAX`. This passes the pixel budget and permits a 4.36 GB PNG read before rejection. Validate render invariants, reject zero dimensions and enforce an independent PNG byte ceiling.

7. **High — `crates/planpaint-domain/src/analysis.rs:129–138`, `crates/planpaint-store-fs/src/analysis.rs:231–244`** — An unrelated room inside an open U-shaped region's bounding box can be declared its child and pass verification, silently changing room membership and merge results. Verify actual raster containment before accepting parent relationships.

8. **High — `crates/planpaint-store-fs/src/analysis.rs:548,605`** — Saving three million valid one-pixel regions produces JSON exceeding the 256 MiB read limit. Save succeeds, but the revision cannot subsequently load. Enforce identical byte and region-count budgets before publishing.

Read-only review. Tests were not executed.