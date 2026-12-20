# Codex review: tasks V.1 and V.2 (fragment merging, square gap ends)

Date: 2026-12-20. Codex CLI, read-only, Critical/High only. Two passes: a review of V.1, then a fix check of V.1 and V.2.

## First pass (V.1): 4 High

| # | Finding | Status |
|---|---------|--------|
| 1 | User barriers could be merged across, also through other regions | Fixed: pairs a barrier separates are recorded; every union is all-or-nothing against them |
| 2 | Rectangles passed the quarter-disc door test (disc clipped to the box) | Fixed: the whole r × r quarter is the template; ≤ 2 % of pixels outside the disc of radius r + 1 |
| 3 | Equal rooms behind thin partitions became stairs | Fixed: treads ≤ 18 pt wide; stair evidence needed (two runs of ≥ 4, a run of ≥ 8, or a landing joining two flights) |
| 4 | Stair merging absorbed rooms at both ends of a flight | Fixed: only a region ending two runs that do not touch (a landing between flights) is attached, and only when no larger than the stair |

## Fix check: 3 new High, partial items

| Finding | Status |
|---------|--------|
| A chamfered 40 × 40 room passed as a door swing | Fixed: the pixel at 0.65 r on the diagonal must be the region's own (the arc, not a chamfer) |
| Tiny rectangles (5 × 4 px at low dpi) passed as doors | Fixed: radius ≥ max(8 px, 4 separators) |
| Five 14 × 32 px rooms at 72 dpi became a stair | Fixed by the evidence rule (one run of 5 is not enough) |
| A single flight cut by its walking line attached rooms at both ends | Fixed: runs that touch each other are one flight, so its end rooms are not landings |
| Quadratic separated-pair checks and per-landing clones | Fixed: each union checks the distinct separated pairs once; no clones |
| `5 * w` overflow on extreme rasters | Fixed: size arithmetic in u64 |
| A barrier sealing an L-shaped opening that no row or column scan crosses between the two regions is not recorded as separating them | Partly open (backlog): needs a barrier-aware adjacency rather than scan lines; barriers still block the merge contact itself |

No finding in `square_ends` (V.2). The fixes for the fix-check findings are covered by unit tests but were not reviewed by Codex again.

Tests: unit tests for each scenario in `crates/planpaint-vision/src/merge.rs` and `confidence.rs`; `ezgi-cati` unchanged (mean IoU 0.993, fragments 1, no merges, 0 proposals).
