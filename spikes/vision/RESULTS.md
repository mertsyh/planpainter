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

Unit tests check the distance transform against brute force, gap sealing at r = 1 vs r = 2, and parent detection.

## Results — fixtures

All at 150 dpi, threshold 128, scored against ground truth with doorway pixels ignored.

| Fixture | r | Rooms found | Mean IoU | Notes |
|---|---:|---:|---:|---|
| basic-two-rooms | 0 | 1 | 0.50 | The two rooms are joined by a plain wall gap with no door symbol, so they **merge** |
| apartment | 0 | 63 | 0.78 | LIVING 0.97, BEDROOM 0.96, KITCHEN 0.98, CLOSET 0.88, **BATH 0.12 (30 fragments)** |
| apartment | 2 | 66 | 0.77 | Closing does not help; BATH drops to 0.06 |
| apartment-combined (rot270, CropBox, UserUnit 2, …) | 0 | 63 | 0.78 | Identical to `apartment`: page variants do not affect detection |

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
- Closed spaces are found and follow the drawn lines precisely.
- **Massive over-segmentation, about 1 200 regions.** Thin lines that are not boundaries split the storey spaces:
  - elevation lines seen beyond the cut;
  - partition and column lines;
  - door and window elevations;
  - the slab joist pattern, where each bay becomes its own cell;
  - stair treads and handrail infill.
- **Open outlines leak.** The roof void is open to the outside and is lost.

## Findings

1. **Raster segmentation is accurate where lines are true boundaries.** IoU is 0.96–0.98 for clean rooms, the edges are exact, it is deterministic, and it is independent of the page transform.
2. **The main error is over-segmentation by non-boundary lines, not leakage.** This holds on both the hatched fixture and the real drawing. Hatching, beyond lines, furniture outlines and joist patterns all create closed cells. Raster processing alone cannot tell a cut wall from an elevation line, because both are thin black lines in the section.
3. **Closing (r > 0) did not help on either input.** It barely changes the fixture IoU, removes nothing structural, and costs 3–4× more time.
   - Default: r = 0.
   - Gaps such as plain wall openings need explicit barriers (TR-04), not morphology.
4. **TR-01 is confirmed.** Vector evidence (stroke width, dash pattern, layer/OCG, hatch pattern objects) is needed to classify lines as boundary vs non-boundary *before* labelling. The 0.4 extraction already provides the path objects; the next step is reading their stroke widths and grouping them.
5. **TR-03 is needed.** A region hierarchy with "merge selected cells into one room" as a first-class user/agent operation is required. On a real sheet the unit of work is a cluster of cells, not a single raster component.
6. **Cost is acceptable for interactive use at 100 dpi.** An A0 page is segmented in 0.6 s with 178 MiB peak at r = 0. 150 dpi costs 3×. This supports analysing at ≤ 150 dpi (D-026). Memory is dominated by u32 labels and union-find, and can be reduced later.

## Limitations

- One real input, and it is a section, not a plan. No scanned or raster PDFs.
- Thresholds and min-area were swept coarsely; there was no tuning.
- Containment uses a bounding-box flood fill per region, which is O(regions × bbox), fine at this scale and unmeasured beyond it.
- No vector-evidence experiment yet (finding 4): that is the obvious next spike before Phase 1 detection work.
