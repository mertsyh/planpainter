# Codex review — stage 2B (2.3–2.4)

Read-only review by Codex CLI; Critical/High only. Fixes: see TASKS.md, "2B review fixes".

- **High — `crates/planpaint-store-fs/src/analysis.rs:170–195,248,260,273` — Unbounded memory allocation.** A hostile record and matching regions JSON can declare a 100,000 × 100,000 canvas, causing a 40 GB allocation before raster validation. Entire PNG and JSON files are also read without limits. Enforce independent byte, pixel and region-count budgets before reading or allocating, with checked arithmetic and fallible allocation.

- **High — `crates/planpaint-domain/src/analysis.rs:110–121` — Quadratic validation.** A valid chain of 500,000 parent references requires approximately 125 billion parent traversals during load. Replace repeated ancestry walks with iterative, three-state cycle detection in O(n).

- **High — `crates/planpaint-store-fs/src/analysis.rs:350–362,377–380,410–428` — Unverified analysis identity.** Saving page 1 with a page-0 identity succeeds, as does saving an identity from another source PDF. Editing the stored page or parameters also passes load verification. Persist the complete render identity, derive the page from it, verify the project source, and recompute the identity digest on load.

- **High — `crates/planpaint-store-fs/src/analysis.rs:360–364` — Deduplication silently accepts corrupt revisions.** Delete a saved PNG and repeat the identical save. It returns success with the existing revision, which remains unloadable. Fully verify matching revisions and compare their assets with the supplied analysis before returning success.

- **High — `crates/planpaint-store-fs/src/analysis.rs:133–145` — Incorrect room classification survives verification.** A border-touching region marked `touches_border=false` passes consistency checks and becomes a candidate room. An unrelated region can likewise be assigned as its parent. Derive border status from verified bounding boxes and validate parent eligibility and containment.

- **High — `crates/planpaint-store-fs/src/analysis.rs:371,402` — Revision identity reuse.** Removing the highest revision allows its number to be assigned to unrelated analysis data, silently retargeting existing `RegionRef`s. A valid `u64::MAX` revision also causes overflow. Persist a durable monotonic revision counter and use checked increments.