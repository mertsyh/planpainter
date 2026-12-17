# Task 0.8 — Quality metrics and visual regression baseline

**Status:** Proposed. Phase 0 · Implements the evaluation approach in TR-08 and TR-17.  
**Authorship:** drafted by Codex CLI (read-only) in parallel with task 0.7, then reviewed and amended by Claude. The amendments are marked *[0.7]*.

## 1. Metric definitions

### 1.1 Ground truth and pixel conventions

Use `planpaint-testkit` ground truth (`planpaint-fixture-truth` v1), independently rasterized from scene geometry at the evaluation DPI.

| Label | Meaning | Evaluation |
|---|---|---|
| `0` | Outside | Unpainted |
| `1` | Wall | Protected |
| `2..=65534` | Room ID | Semantic floor area |
| `65535` | Door opening | Excluded from overlap scores, evaluated separately |

Floor truth continues beneath furniture, text, hatches and door swings. Pixel centres follow D-017 at `(x + 0.5, y + 0.5)`. Reject mismatched dimensions, DPI or coordinate transforms. Never resize predictions to make a comparison pass.

### 1.2 Region detection

Let `Gᵢ` be truth room *i* and `Pⱼ` a predicted candidate mask after applying the declared containment policy. Remove ignore pixels from both for overlap calculations. Match each room independently to its highest-IoU candidate, breaking ties by canonical candidate ID. Allow shared matches so merges remain observable.

| Metric | Definition |
|---|---|
| Room IoU | `|Gᵢ ∩ Pⱼ| / |Gᵢ ∪ Pⱼ|`. Missing match scores zero. Report per room, macro mean and minimum. |
| Precision / recall | Intersection divided by predicted area / truth area respectively. |
| Spill | `|Pⱼ \ Gᵢ|`, both absolute pixels and fraction of predicted area. Split into wall, outside and other-room pixels. |
| Door-gap leakage | For each opening connecting rooms *i* and *k*, report `|Pⱼ ∩ Gₖ| / |Gₖ|` in both directions. Report exterior leakage separately for entrance openings. |
| Merge | Flag adjacent rooms sharing the same nonempty best match. Also report every candidate spanning multiple room cores, including unmatched candidates. |
| Fragmentation | Number of distinct predicted candidate IDs intersecting each truth room core, minus one, floored at zero. Report missing rooms separately. |
| Boundary F-score | Extract inner boundaries using four-neighbour label changes, excluding transitions into ignore pixels. Precision and recall count predicted and truth boundary pixels within **1 px Euclidean distance** of the opposite boundary. Report their harmonic mean and maximum symmetric displacement. |

Derive opening adjacency from the two sides of each truth opening polygon. Record whether the predicted component connects those sides through the opening using four-connectivity. This distinguishes actual door leakage from overlap caused elsewhere.

Report raw and containment-resolved detection separately. The proposed 1 px boundary tolerance is a diagnostic convention motivated by spike 0.4. Its corrected results establish coverage differences, without proving a universal displacement bound. Retain strict IoU and spill alongside tolerant boundary scores.

### 1.3 Export fidelity

Reproduce the corrected measurement in `spikes/pdfium-render/src/export.rs`. Render the original and reopened export with identical profiles. On the 8-bit sRGB grid, expected channel value is `round(original × paint_factor)` inside an approved room and `original` elsewhere. Define `E` as the maximum absolute channel error per pixel.

A **core** pixel has a complete, uniformly labelled `(2r+1)²` neighbourhood, where `r = max(1, floor(dpi/75))`, giving 2 px at 150 dpi and 4 px at 300 dpi. Remaining pixels form the edge band. Doorway classification takes precedence.

| Pixel class | Required measurements |
|---|---|
| Room core | Total, exact mismatches (`E > 0`), failures (`E > 6`), maximum channel error, mean absolute channel error |
| Room edge | Total and failures (`E > 6`), plus combined whole-room success rate |
| Non-room core and edge | Separately count pixels changed by more than 6/255 in any channel, with denominators |
| Doorway | Count pixels changed by more than 6/255, separately per opening and overall |
| Wall core | Output/original darkness ratio, with darkness summed as `255 − channel` |
| Room-core ink | Original has any channel `< 200`. Preserved when output RGB sum is at most expected RGB sum + 36 |

For every class retain integer counts, including exact mismatches and maximum error. Derive percentages for display. Empty denominators produce `N/A`.

**Measured reference** — `apartment-white-bg`, 150 dpi, spike 0.6 raw `export.json`.

| Measurement | Multiply overlay | Raster overlay |
|---|---:|---:|
| Core maximum error | 72 | 1 |
| Core exact mismatches | 46,873 | 45,951 |
| Room-edge failures | 1,606 | 0 |
| Non-room core / edge spill | 0 / 0 | 0 / 0 |
| Changed doorway pixels | 166 | 0 |
| Extractable labels | 7/7 | 7/7 |

Both methods demonstrate why tolerance-only percentages conceal meaningful differences. At 300 dpi the raster overlay additionally produces 29,878 room-edge failures.

Require successful reopening, identical page count and geometry, expected text extraction, and exact source-byte prefix preservation for incremental overlays. Retain dirty-state without isolation and magenta raster without soft mask as negative controls.

**Raster composition note *[3.10]*:** the engine never paints ink pixels, so in its PNG/TIFF output grey ink inside rooms keeps its original value instead of `round(original × paint_factor)`. The `ink` class then fails by design; line preservation of the engine is checked as "no dark pixel gets lighter" (`Engine::quality`, `crates/planpaint/tests/quality.rs`).

### 1.4 Lessons from spike 0.7 *[0.7]*

- **Over-segmentation is the dominant failure, not leakage.**
  - On fixtures, hatching split BATH into 30 fragments.
  - On a real section drawing there were about 1 200 regions.

  So report, per room and in total:
  - fragment count;
  - the share of the room covered by its largest fragment;
  - the total number of candidate regions per page.

  A regression that doubles the region count must fail even if the matched-room IoU stays flat.
- **Real plans have no ground truth.** Private local plans get a separate *unlabelled* regression class, never committed (`testpdfs/` is git-ignored). It records:
  - an exact hash of the canonical label map for a fixed profile;
  - region and room counts;
  - timing and peak memory;
  - a preview image reviewed by a human when the hash changes.

  Metric-based pass/fail applies only to labelled fixtures.
- **Labelled real plans (task 2.11)** are the exception: the maintainer labels rooms as region ids of one analysis, which is frozen into a private truth map in `testpdfs/`. Ink and unassigned pixels are ignored, so these measure merges, fragments and missing rooms only, not spill or boundary accuracy. See `crates/planpaint/tests/real_plan.rs`.

## 2. Implementation ownership

Extend the existing dev-only `crates/planpaint-testkit` with `metrics::{regions, export, boundary}` and `regression`. Keep PDFium loading, rendering and PDF inspection in the spike or integration runner. No engine dependency on testkit.

```rust
pub fn regions(
    truth: &GroundTruth,
    labels: &LabelMap,
    predicted: &CandidateMap,
    policy: &RegionPolicy,
) -> Result<RegionReport, MetricError>;

pub fn boundary(
    expected: MaskView<'_>,
    actual: MaskView<'_>,
    ignore: MaskView<'_>,
    tolerance_px: f64,
) -> Result<BoundaryReport, MetricError>;

pub fn export(
    original: RgbView<'_>,
    reopened: RgbView<'_>,
    labels: &LabelMap,
    paint: &PaintSpec,
    policy: &ExportPolicy,
) -> Result<ExportReport, MetricError>;

pub fn compare_baseline(
    expected: &Baseline,
    actual: &QualityReport,
) -> Result<RegressionReport, MetricError>;
```

Use versioned JSON reports, integer `u64` counters, deterministic ordering and explicit metric/profile versions. Unit-test perfect, missing, merged, split, shifted and deliberately leaking masks, plus channel errors of 0, 1, 6 and 7.

## 3. Visual regression procedure

### Baseline contents

Generate fixtures at test time. Commit compact manifests and expected metric reports under `tests/visual-regression/goldens/v1/`, with selected lossless reference renders for visual review. Keep generated PDFs, temporary images and diffs under `target/`.

Initial matrix:

- All 11 catalog fixtures at 72 and 150 dpi, including walls-only controls.
- Detection profiles established by Task 0.7, including plain and swung door gaps.
- Four export inputs from 0.6 at 150 and 300 dpi, including white background, combined transforms and dirty graphics state.
- Separate whole-page and tiled rendering cases for `apartment` and `apartment-combined`.

### Identity and comparison

Each baseline records source SHA-256, fixture and metric versions, algorithm parameters, seed, platform, renderer and binding versions, and the complete render profile:

- PDFium `chromium/8179`, verified DLL SHA-256 from spike 0.4, `pdfium-render 0.9.7`.
- Effective boxes, rotation, independently read UserUnit, DPI, canvas dimensions and affine matrix.
- Matrix rendering with `k = UserUnit × dpi / 72`, white background, flags `0`, OCG state and pixel format.
- Whole/tiled mode, tile-grid origin, core dimensions and halo.

| Artifact | Comparison |
|---|---|
| Generated PDF, canonical truth JSON, raw label-map samples | Exact SHA-256 |
| Canonically relabelled predictions and repeated same-profile decoded renders | Exact SHA-256 |
| Reopened export against intended composition | Class-specific tolerances and counts from §1.3 |
| Different renderer builds or tile grids | Separate baselines and diagnostic visual diffs |

Hash decoded pixels in a fixed channel order, excluding padding, PNG metadata and timestamps. Compare exported PDFs structurally and visually. Whole-file export hashes are unnecessary where serialization metadata can vary.

### Execution and review

1. Run each case twice in fresh processes. Canonicalize component IDs by first raster-scan pixel. Require identical same-profile hashes and integer reports.
2. Compare against the reviewed baseline. Fail on identity mismatch, structural failure, nondeterminism, new spill or merge, or deterioration beyond recorded per-case limits. Emit before/after images, classified error heatmaps and metric deltas.
3. Update goldens only through an explicit regeneration mode. Review the reason, changed profiles, numerical deltas and visual evidence together in a PR. CI never rewrites expected results.
4. Version intentional changes to metric definitions or render profiles. Preserve the previous baseline for comparison during migration.

The first Task 0.7 measurements establish detection baselines. Spike 0.6 supplies export reference measurements. Neither establishes general product acceptance percentages.

## 4. Phase 0 exclusions

- Production vision, compositing, export or project-format implementation.
- Universal quality thresholds before representative labelled evaluation data exists.
- Cross-platform or cross-viewer equivalence guarantees.
- Private-plan redistribution, production PDFium packaging and full CI infrastructure.
- Confidence calibration, semantic classification and automatic approval of ambiguous regions.

**Task 0.8 exit criterion:** reviewed metric definitions, dev-only API contract, versioned baseline specification, reproducible comparison procedure and documented update policy. Architecture decisions remain with Task 0.9.