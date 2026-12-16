## Task 0.7 — Review of `841edca`

### High — Containment rejects valid children
**`spikes/vision/src/lib.rs:302–303,361–363`**

Containment assumes an enclosing region has more foreground pixels than its child. A thin surrounding region can enclose a much larger interior. The area check rejects that relationship, promoting the interior to a separate room. Sorting by foreground area can also select the wrong parent in nested structures.

**Fix:** Remove the foreground-area restriction. Order candidate containers by bounding-box area and use the existing complement flood fill to establish containment. Add a regression test with a thin enclosing ring and a larger interior.

### High — Leakage can escape the merge metric
**`spikes/vision/src/eval.rs:69–89`**

Only each truth room’s largest-overlap detection is checked for merging. If two rooms each retain 94% in separate detections while a third detection connects the remaining 6% of each, both score IoU 0.94, `merged_rooms = 0`, `foreign_share = 0`, and `spill_px = 0`. The cross-room leak goes unreported.

**Fix:** Evaluate every detected root against the overlap matrix independently of best-match selection. Flag detections covering more than 5% of multiple truth rooms and count all affected rooms.

### High — Exact boundaries and transform independence are contradicted by measurements
**`spikes/vision/RESULTS.md:31,65`**

The saved fixture results differ in 11 of 12 configurations at 150 dpi. Even the cited threshold-128, radius-0 comparison gives mean IoU 0.783088173 versus 0.783088592. Rounded agreement conceals differences. No boundary measurement establishes exact edges.

**Fix:** Report approximate agreement and measured differences. Remove the exactness claim unless supported by pixel-level mask and boundary comparisons.

### High — The real-drawing conclusions exceed the evidence
**`spikes/vision/RESULTS.md:66–70` · `spikes/pdfium-render/src/vision.rs:138–163`**

The private-input driver measures counts, timing and memory without ground truth. These measurements cannot establish that fragmentation dominates leakage or that closing provides no quality benefit. The spike also performs no vector-assisted comparison, so it cannot establish that vector evidence is necessary.

**Fix:** Distinguish qualitative preview observations from measured fixture results. Limit the closing-quality conclusion to labelled fixtures and describe vector assistance as an untested hypothesis.