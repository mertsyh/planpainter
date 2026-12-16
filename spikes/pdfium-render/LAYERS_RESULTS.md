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

4. **Metrics.** There is no ground truth, so only proxies are used, and they can move in the right direction for the wrong reason:
   - **Text anchors:** 145 non-blank characters (room names, levels), mapped through `user_to_canonical` (ADR 0001) to pixels. The metric counts how many land in a detected room, and in how many distinct rooms. A merge of several rooms can *raise* the first count while lowering the second.
   - **Largest room:** the share of the canvas covered by the largest detected room, *including* its contained regions.
   - **Coverage histogram** of non-white pixels, where coverage = 255 − mean RGB. Each run records its render flags.

   Previews were inspected visually; those observations are qualitative.

## Results (r = 0)

| Variant | dpi | thr | Regions | Rooms | Largest room | Anchors in rooms | Rooms with anchors |
|---|---|---|---|---|---|---|---|
| all | 100 | 128 | 34 | 33 | 0.7% | 46/145 | 3 |
| all | 150 | 128 | 45 | 44 | 0.7% | 40/145 | 4 |
| all | 200 | 128 | 55 | 54 | 0.7% | 52/145 | 11 |
| all | 300 | 128 | 47 | 46 | 0.7% | 24/145 | 1 |
| all | 100 | 32 | 139 | 91 | 22.1% | 75/145 | 6 |
| all | 150 | 32 | 156 | 100 | 22.3% | 76/145 | 6 |
| all | 200 | 32 | 156 | 102 | 22.5% | 76/145 | 6 |
| all | 300 | 32 | 157 | 101 | 22.5% | 76/145 | 6 |
| no-hatch | 200 | 32 | 165 | 111 | 22.5% | 76/145 | 6 |
| no-hatch-furn-text | 200 | 32 | 146 | 142 | 6.6% | 88/145 | 7 |
| structure | 200 | 32 | 145 | 141 | 6.6% | 88/145 | 7 |

**Coverage of non-white pixels, variant `all`:**

| Rendering | 1–31 | 32–127 | 128–254 | 255 |
|---|---|---|---|---|
| Default, 100–300 dpi | 15–26% | 63–65% | 11–17% | 0–2% |
| Aliased (`FPDF_RENDER_NO_SMOOTHPATH`), 100–300 dpi | 1–2% | 71–73% | 21–23% | 4–5% |

Closing (r = 2) reduced the number of anchors inside rooms in every variant: 35–77 vs 75–89. The complete table is in `target/spike-0.4/layers.json`.

## Findings

**Measured (proxy level):**

1. **Most drawn pixels are mid-grey.**
   - Path anti-aliasing is off in the aliased runs; only text stays smoothed, and only 1–2% of non-white pixels remain faint.
   - Even then, 71–73% of non-white pixels have coverage 32–127, below the 0.7 threshold of 128.
   - This **strongly suggests** that the plotted lines themselves are light (grey or coloured CAD pens). It is not proven: per-path stroke colours were not read.
2. **Threshold 128 leaves almost nothing enclosed.** The largest room is 0.7% of the canvas at every dpi, even counting contained regions, and at most 11 rooms hold an anchor.
3. **Threshold 32 changes the proxies.**
   - Up: anchors in rooms (75–76 vs 24–52) and the largest room (22%).
   - Down: distinct rooms with anchors (6 vs up to 11).
   - So part of the gain is merging, and **this run cannot show whether threshold 32 is more accurate overall**. Qualitatively, the terrace, main hall, WC, lifts, stair core and stairs appear as separate regions in the preview, but the hall also joins the corridor north of the lifts.
4. **Between 100 and 300 dpi the proxies barely change** at threshold 32. DPI sufficiency for accuracy is not established.
5. **Hiding hatch layers changed the proxies little.**
6. **Closing (r = 2) lowered anchors in rooms** in every variant; whether it lowers accuracy is unmeasured.

**Qualitative (previews):**

7. **Layer filtering is unreliable as automatic evidence.**
   - **Hiding a layer can remove a real boundary.** In `structure`, the terrace parapet is on a hidden layer, so the terrace leaks to the page border. That is why the largest room drops from 22% to 6.6%; it is not an improvement.
   - **Layer hygiene is poor:** chairs and tables are on the main wall layer, because blocks inherit their insertion layer.
8. **Remaining over-segmentation:** stair treads, bands between parapet lines and the detail rings of the round balconies split into many small regions. These are cases for cell merging (TR-03).

## Conclusions for the engine (hypotheses to test with labelled data)

- **Ink should probably mean "not background", not "darker than 50%".**
  - Phase 2 should evaluate a low coverage threshold or a colour-aware ink test against labelled real plans.
  - Render profiles and golden baselines must record the threshold and render flags (`QUALITY_METRICS.md`).
  - The 0.7 fixtures used black lines only. Testkit needs fixtures with grey and coloured hairlines, which is a negative control for this failure.
- **CAD layers are hints, not truth.**
  - Layer roles should be assignable by the user or agent and recorded as evidence with provenance (D-022, ADR 0003).
  - Hiding layers must never silently remove boundaries.
- **Next measurements:**
  - per-path stroke colour and width (PDFium path objects);
  - a labelled ground truth for at least one real plan, so that leakage, merges and splits can be scored;
  - other CAD exporters;
  - paper-space viewports.

## Review fixes (Codex, `docs/CODEX_1.10_REVIEW.md`)

- **Light-ink share:** it was computed only over pixels with coverage ≥ 32, and line colour was claimed as the cause. Now the full histogram is reported, with flags, and the cause is a hypothesis.
- **Largest room:** it ignored contained regions; now they are summed per room.
- **Anchor mapping:** it assumed a zero page origin; it now uses `user_to_canonical`.
- **Overreaching claims:** "dominant failure", "fixes most of it", "300 dpi brings no gain" and "closing hurt" were stated as measured; they are now proxy observations or hypotheses. 150 dpi was added to the sweep.
