# Task 1.10: vector-evidence experiment on a real plan

- **Date:** 2026-12-16
- **Command:** `spike-pdfium-render layers <file.pdf> [groups.txt]` (`src/layers.rs`).
- **Input:** one real AutoCAD 2024 floor plan, a roof-terrace floor. It was plotted to PDF with default settings: Letter landscape, 792 × 612 pt, about 9 500 paths, 17 text objects, 33 optional-content groups (OCGs, one per CAD layer). The file is private (`testpdfs/`); only aggregate numbers appear here.
- **Status:** throwaway spike, not engine code.

## Question

Does vector evidence reduce the over-segmentation seen in 0.7? The evidence tested here is CAD layers exported as OCGs: hiding hatch, furniture and text layers before rendering and segmenting.

## Method

1. **Layer selection.** lopdf rewrites `/OCProperties /D` so that only the selected OCGs are visible. PDFium honours the default configuration: with no layer on, the page renders empty.
2. **Segmentation.** Each variant is rendered at 100, 200 and 300 dpi (matrix mode) and segmented with `spike-vision` at:
   - ink threshold 128 (coverage ≥ 50%) or 32 (≥ 12.5%);
   - closing radius r = 0 or 2;
   - min_area 100 pt².
3. **Variants:**

   | Variant | Visible layers |
   |---|---|
   | `all` | all 33 layers |
   | `no-hatch` | all except the 6 hatch layers (27) |
   | `no-hatch-furn-text` | also without furniture, text, beams, ventilation and elevation-view layers (18) |
   | `structure` | only walls, columns, windows, doors, stairs, shafts, lifts and edges (16) |

4. **Metrics.** There is no ground truth. Two proxies are used:
   - **Text anchors:** 145 non-blank characters (room names, levels), mapped to page pixels. The metric counts how many land in a detected room, and in how many distinct rooms.
   - **Largest room:** the share of the page covered by the largest detected room.

   Previews were inspected visually; those observations are qualitative.

## Results (r = 0)

| Variant | dpi | thr | Regions | Rooms | Largest room | Anchors in rooms | Rooms with anchors |
|---|---|---|---|---|---|---|---|
| all | 100 | 128 | 34 | 33 | 0.7% | 46/145 | 3 |
| all | 200 | 128 | 55 | 54 | 0.7% | 52/145 | 11 |
| all | 300 | 128 | 47 | 46 | 0.7% | 24/145 | 1 |
| all | 100 | 32 | 139 | 91 | 19.6% | 75/145 | 6 |
| all | 200 | 32 | 156 | 102 | 19.8% | 76/145 | 6 |
| all | 300 | 32 | 157 | 101 | 19.9% | 76/145 | 6 |
| no-hatch | 200 | 32 | 165 | 111 | 19.8% | 76/145 | 6 |
| no-hatch-furn-text | 200 | 32 | 146 | 142 | 6.6% | 88/145 | 7 |
| structure | 200 | 32 | 145 | 141 | 6.6% | 88/145 | 7 |

Closing (r = 2) reduced the number of anchors inside rooms in every variant: 35–77 vs 75–89. The complete table is in `target/spike-0.4/layers.json`.

## Findings

**Measured:**

1. **Light ink is the dominant failure, not over-segmentation.**
   - At the 0.7 default threshold (128), 77–85% of all drawn ink pixels have coverage between 12.5% and 50%, so they count as free space.
   - With aliased rendering (`FPDF_RENDER_NO_SMOOTHPATH`) the share is still 71–75%. The cause is therefore line colour: CAD plots draw most lines grey or coloured. Anti-aliasing contributes, but it is not the main cause.
   - At threshold 128, walls leak at every dpi: the largest room is only 0.7% of the page, and almost nothing is enclosed.
2. **Lowering the threshold to 32 fixes most of it, at every dpi.**
   - The terrace, main hall, WC, lifts, stair core and stairs become separate regions (qualitative, from previews).
   - Anchors in rooms rise from 24–52 to 75–76.
   - 100 dpi already gives about the same counts as 300 dpi.
3. **Hiding hatch layers changed little:** the hatching in this plan is thin and sits in walls, not in rooms.
4. **Closing (r = 2) hurt** on this plan, as on the 0.7 fixtures.

**Qualitative (previews):**

5. **Layer filtering is unreliable as automatic evidence.**
   - **Hiding a layer can remove a real boundary.** In `structure`, the terrace parapet is on a hidden layer. The terrace therefore leaks to the page border and is lost, while the core rooms stay the same. This explains the drop in the largest room from 19.8% to 6.6%; it is not an improvement.
   - **Layer hygiene is poor:** chairs and tables are on the main wall layer, because blocks inherit their insertion layer. So `structure` still contains the furniture.
6. **Remaining over-segmentation:** stair treads, the bands between parapet lines, and the detail rings in the two round balconies split into many small regions. These are cases for cell merging (TR-03), not for a better threshold.

## Conclusions for the engine

- **Ink must mean "not background", not "darker than 50%".**
  - Phase 2 analysis uses a low coverage threshold (about 32/255) or a colour-aware ink test.
  - Render profiles and golden baselines must record the threshold (`QUALITY_METRICS.md`).
  - The 0.7 fixtures used black lines only, so they could not show this. Testkit needs fixtures with grey and coloured hairlines, which is a negative control for this failure.
- **CAD layers are hints, not truth.**
  - Layer roles (wall, furniture, hatch, text) should be assignable by the user or agent and recorded as evidence with provenance (D-022, ADR 0003).
  - Hidden layers must never silently remove boundaries; an agent should see the effect in a preview first.
- **Default analysis DPI:** 100–150 dpi is enough on this sheet (D-026); 300 dpi brought no gain.
- **Still untested:**
  - stroke width and colour per path as evidence (PDFium path objects);
  - text as room seeds;
  - plans exported by other CAD tools;
  - plotted sheets with paper-space viewports;
  - any measurement against labelled truth on a real plan.
