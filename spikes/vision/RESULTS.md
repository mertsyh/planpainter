# Spike 0.7 — Rust-native region detection

- **Date:** 2026-12-16
- **Task:** `docs/TASKS.md` 0.7, D-014 (Rust-native default), TR-03, TR-04 and TR-01.
- **Code:** `spikes/vision` (pure Rust library, no OpenCV), driven by `spike-pdfium-render vision [file.pdf]`.
- **Raw output:** `target/spike-0.4/vision.json` and preview PNGs in `target/spike-0.4/vision/`.

## Question

How far does a plain raster pipeline (threshold → closing → label → containment) get on rendered plans, and which failure modes need more than raster processing?

## Pipeline

1. **Ink:** coverage ≥ threshold (64 or 128 of 255).
2. **Closing:** ink dilated by an exact Euclidean distance transform of radius `r`. Free space is then labelled with 4-connectivity and union-find, and labels are renumbered in raster order, so the result is deterministic.
3. **Regrow:** regions grow back into the dilation ring by breadth-first search (≤ r steps) without entering original ink.
4. **Filtering:** regions touching the border are "outside", and regions under 100 pt² are dropped.
5. **Containment:** a region enclosed by another region's outer boundary becomes its child. Furniture inside a room is therefore part of that room.

Unit tests check the distance transform against brute force, gap sealing at r = 1 vs r = 2, parent detection including a thin ring around a larger interior, and the merge metric on a leak outside the best matches.

## Results — fixtures

All at 150 dpi, threshold 128, scored against ground truth with doorway pixels ignored.

| Fixture | r | Rooms found | Mean IoU | Notes |
|---|---:|---:|---:|---|
| basic-two-rooms | 0 | 1 | 0.50 | The two rooms are joined by a plain wall gap with no door symbol, so they **merge** |
| apartment | 0 | 63 | 0.78 | LIVING 0.97, BEDROOM 0.96, KITCHEN 0.98, CLOSET 0.88, **BATH 0.12 (30 fragments)**. One detection, the bath-door swing area, covers more than 5% of both LIVING and BATH: **2 rooms merged**. |
| apartment | 2 | 66 | 0.77 | Closing does not help; BATH drops to 0.06 |
| apartment-combined (rot270, CropBox, UserUnit 2, …) | 0 | 63 | 0.78 | Same as `apartment` within rounding: mean IoU differs by at most 4.6·10⁻⁵ across the 12 configurations at 150 dpi; it is not bit-identical |

From the preview `apartment-150dpi-r2.png`:
- Rooms with solid walls are found cleanly, and furniture correctly becomes children of their room.
- **Door swings assign the swing wedge to one side.** That costs CLOSET 12% of its IoU and LIVING a little.
- **Hatching shatters a room.** BATH is split into ~30 strips by its 45° hatch lines.
- **A plain wall gap merges two rooms.** That needs barriers (TR-04).

## Results — real CAD drawing (private, local only)

- **Input:** an architectural **section** (A0 portrait, 2384 × 3370 pt): 11 118 path objects, 42 156 segments, 25 text objects, outline walls (not filled).
- **Not representative of every use:** a section, not a floor plan. A floor plan is still needed.

| dpi | thr | r | Regions kept | Rooms | Segment ms | Peak WS |
|---:|---:|---:|---:|---:|---:|---:|
| 100 | 64 | 0 | 1175 | 1166 | 598 | 178 MiB |
| 100 | 64 | 2 | 1147 | 1129 | 1881 | 307 MiB |
| 150 | 64 | 0 | 1197 | 1177 | 1920 | 382 MiB |
| 150 | 128 | 2 | 1189 | 1184 | 5910 | 638 MiB |

Render time is 100 ms (100 dpi) and 197 ms (150 dpi).

From the preview `kesit-100dpi-t64-r0.png`:
- **Qualitative only.** There is no ground truth for this drawing, so every statement in this subsection is a visual observation, not a measurement.
- Closed spaces are found and visually follow the drawn lines.
- **Massive over-segmentation, about 1 200 regions.** Thin lines that are not boundaries split the storey spaces:
  - elevation lines seen beyond the cut;
  - partition and column lines;
  - door and window elevations;
  - the slab joist pattern, where each bay becomes its own cell;
  - stair treads and handrail infill.
- **Open outlines leak.** The roof void is open to the outside and is lost.

## Findings

**Measured on labelled fixtures:**

1. **Clean rooms are segmented well.** Rooms with solid walls and door symbols reach IoU 0.96–0.98, or 0.88 for CLOSET, which loses its door-swing wedge.
   - The results are nearly independent of the page transform (≤ 4.6·10⁻⁵ difference in mean IoU), but not bit-identical.
   - No boundary-displacement measurement was made, so no claim is made about edge accuracy.
2. **Hatching causes over-segmentation:** BATH is split into 30 fragments, IoU 0.12.
3. **Openings merge rooms.** A plain wall gap merges the two rooms of `basic-two-rooms`, and a door-swing area merges LIVING and BATH in `apartment`. That needs barriers (TR-04).
4. **Closing (r > 0) did not improve any fixture score** and costs 2–3× more time. Default for now: r = 0. This conclusion holds for these fixtures only; on the real drawing only counts and timings were measured.

**Observed on the real section (no ground truth, qualitative):**

5. **The preview shows many regions split by lines that are not room boundaries:** about 1 200 regions. The lines include elevation lines beyond the cut, joists, door and window elevations, and stair treads. Whether over-segmentation dominates leakage on real drawings is **not measured**; it needs labelled real plans.
6. **Cost:** an A0 page is segmented in 0.6 s at 100 dpi with a 178 MiB peak at r = 0, and in 2.2 s at 150 dpi. This supports analysing at ≤ 150 dpi (D-026). Memory is dominated by u32 labels and union-find.

**Hypotheses for the next step (untested):**

7. **Vector evidence before labelling (TR-01).** Using stroke width, hatch and pattern objects, and layers to separate boundary from non-boundary lines may remove most of the over-segmentation in 2 and 5. The spike did not test this.
8. **Cell merging (TR-03).** Making "merge these cells into one room" a first-class user/agent operation is the fallback when the evidence is ambiguous.

## Review fixes (Codex, `docs/CODEX_0.7_REVIEW.md`)

- **Containment** ordered candidate containers by pixel area and required the container to have more pixels than the child. That rejected a thin ring around a larger interior. Containers are now ordered by bounding-box area, and the only requirement is a strictly smaller child bounding box. A regression test covers the thin-ring case.
- **The merge metric** only looked at each room's best match. It now checks every detection, and reports `merging_detections` and `merged_rooms`. A regression test covers a leak hidden outside the best matches; on `apartment` this new metric exposed the LIVING + BATH merge.
- **The report** overstated three things: exact edges, transform independence, and conclusions from the unlabelled drawing. Those are now separated into measured, qualitative and hypothesis.

## Limitations

- One real input, and it is a section, not a plan. No scanned or raster PDFs.
- Thresholds and min-area were swept coarsely; there was no tuning.
- Containment uses a bounding-box flood fill per region, which is O(regions × bbox), fine at this scale and unmeasured beyond it.
- No vector-evidence experiment yet (finding 4): that is the obvious next spike before Phase 1 detection work.
