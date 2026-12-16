# Codex review — stage 2A (2.1–2.2)

Read-only review by Codex CLI; Critical/High only. Both findings fixed (see TASKS.md, "2A review fixes").

- **High — `crates/planpaint-vision/src/lib.rs:67–68`** — Floating-point conversion changes segmentation decisions. At 100 DPI, `close_radius_cpt=36` evaluates to `0.49999999999999994`, rounding to 0 instead of 1 and leaving a one-pixel partition gap open. At 110 DPI, `min_area_pt2=1296` yields 3024 instead of 3025. **Fix:** Use exact rational conversion for integral DPI and add regression tests for both boundaries.

- **High — `docs/TASKS.md:333`** — The claim that results reproduce spike 0.7 exactly is false. The spike reports 30 BATH fragments using a >1% overlap cutoff. The new golden reports 58 BATH fragments and 62 total using distinct intersecting candidates minus one. Matching also changed from maximum overlap to maximum IoU. **Fix:** Document the metric changes and restrict the reproduction claim to verified comparable results.

Read-only review. Tests were not executed.