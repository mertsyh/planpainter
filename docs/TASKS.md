# Task Board

This is the shared task source for all contributors and coding agents. Keep it current. Do not mark a task done without tests or evidence. Phase and handoff status live in `PROJECT_STATUS.md`.

## Phase 0 — Architecture validation

Order follows `TECHNICAL_REVIEW.md` §12. Fixture generator first, because every spike measures against it.

- [x] 0.1 Repository hygiene: `git init`, fixture-friendly `.gitignore`, `AGENTS.md`/`CLAUDE.md` pointers, low-priority doc conflicts fixed.
- [x] 0.2 Record cheap decisions: D-007, D-014 (amended), D-016 accepted; other review items recorded (D-017 to D-026).
- [x] 0.3 Minimal Cargo workspace skeleton for spikes + synthetic plan fixture generator (rooms, door gaps, furniture, text, hatches, rotation, CropBox, UserUnit, OCG, white background rectangle) with ground-truth masks. Rendering of the generated PDFs is verified in 0.4.
- [x] 0.4 PDFium spike: inspect boxes/rotation/UserUnit, whole-page and tiled render, path and text extraction; time and peak memory for A3/A1/A0 at 150/300/600 DPI. Includes dependency and license notes for PDFium binaries and binding. **First step:** render every testkit fixture and confirm it matches its ground truth (validates both the generator and the D-017 rotation direction).
- [x] 0.5 Coordinate spike: typed coordinates; page ↔ raster ↔ PDF user space round-trip tests over all rotation/box fixtures.
- [x] 0.6 Export spike: compare multiply overlay, underlay, raster overlay with soft mask, full rasterization; re-render and diff, text extractability, file size, opaque white fills.
- [x] 0.7 Vision spike (Rust-native): threshold → close → label → containment; IoU, spill, door-gap leakage on fixtures and 1–2 private local plans.
- [x] 0.8 Define quality metrics implementation and baseline visual regression procedure.
- [x] 0.9 ADRs for D-017 to D-021; resolve D-010, D-012, D-013 as evidence allows. D-009 stays deferred.
- [x] 0.10 Phase 0 architecture report; update ROADMAP/TASKS for Phase 1.

## Phase 1 — Foundation

Order follows ROADMAP Phase 1 and `docs/PHASE0_REPORT.md` §4.

- [x] 1.1 Production workspace skeleton (ADR 0005): `planpaint-domain`, `planpaint-raster`, `planpaint-application`, `planpaint-pdf-pdfium`, `apps/planpaint-cli`; `xtask` allowed-dependency check; CI (Windows x64), `cargo-deny` licenses and advisories.
- [x] 1.2 Typed geometry and `PageGeometry` in domain (from `spikes/coordinates`), with its tests.
- [x] 1.3 PDFium adapter: worker thread, bitmap safety (Codex F06), F01 resolution, lopdf metadata reader with cross-check, invalid-page errors.
- [x] 1.4 Versioned project schema and project creation/opening (ADR 0003 skeleton).
- [x] 1.5 Page rendering with render profile and cache; tiled path under a memory budget.
- [x] 1.6 PNG export.
- [x] 1.7 CLI: create, import, inspect, render, export.
- [x] 1.8 Testkit metrics module and first golden baselines (`docs/QUALITY_METRICS.md`).
- [x] 1.9 Integration and determinism tests.
- [x] 1.10 Vector-evidence experiment on a real floor plan (`spikes/pdfium-render/LAYERS_RESULTS.md`).

## Phase 2 — Vision and region detection

Split into stages; each stage ends green (tests, clippy, check-deps, deny) and with a Codex review before the next starts. Evidence rules: every metric has a negative control; reports separate measured, qualitative and hypothesis.

**2A — Baseline detection in the engine**
- [x] 2.1 `planpaint-vision`: promote the spike segmenter (ink test, optional closing, labelling, border/min-area, containment) onto `planpaint-raster`; score it on testkit fixtures with the 1.8 metrics.
- [x] 2.2 Preprocessing profile (ink threshold/colour test, closing, min area) as part of the analysis identity; testkit fixtures with grey and coloured hairlines (the 1.10 failure) as negative controls.

**2B — Region model and storage**
- [x] 2.3 Domain region model: analysis identity (render identity + profile + algorithm version), regions (id, area, bbox, parent, flags).
- [x] 2.4 Analysis revisions in the project: content-addressed label map and region metadata (ADR 0003), immutable once written.

**2C — Edit primitives**
- [x] 2.5 Barriers: page-space virtual walls applied before labelling; recorded with provenance.
- [x] 2.6 Merge and split of cells as operations producing derived regions.

**2D — Evidence and confidence**
- [x] 2.7 Vector and text evidence port (PDFium path/text extraction) with the D-013 path-coordinate verification.
- [x] 2.8 Confidence features, uncertainty states, conservative gap analysis and proposed barriers.

**2E — Interfaces and evaluation**
- [x] 2.9 Region preview and annotated overview images.
- [x] 2.10 CLI `analyze` and `regions` commands (`--json`).
- [x] 2.11 Visual regression set, including one real plan with labelled truth (maintainer-provided room outlines).
- [x] 2.12 Thin MCP slice: open project, inspect page, list regions (D-025).

## Phase 3 — Painting and composition

Goal: colour and texture regions while protecting the drawing (ROADMAP Phase 3; ADR 0002, ADR 0003, D-023, D-024, D-028). A Codex review follows each stage.

**3A — Paint model and history**
- [x] 3.1 Operation log: `history.jsonl` records (id, parent, type, inputs, targets, parameters, actor, versions, status), replay of the active ancestry, undo/redo by moving the head, single-writer lock and `expected_revision` checks (ADR 0003, D-024 locking).
- [x] 3.2 Solid colour paint: targets are `(analysis_revision, region_id)` references with a child policy (include, exclude, explicit selection); the effective paint area is derived by replay; approval policy enforced (D-024).
- [x] 3.3 Composition and line protection: 8-bit sRGB Multiply reference composition (ADR 0002) so ink stays visible; protected areas take precedence; painted PNG export.

**3B — Materials and textures**
- [x] 3.4 Drawing scale per page with its source (declared, calibrated from a dimension, manual) (D-023).
- [x] 3.5 Material schema v1 and texture import into content-addressed `assets/`: user files and agent-fetched files with provenance and license; input validation and size caps (D-028).
- [x] 3.6 Texture fill with pattern settings: angle, scale %, offset, anchor, opacity, tint, blend mode (limited set), seed; physical tile size from the drawing scale; per-region override; deterministic output.
- [~] 3.7 ~~Small bundled material catalog~~ — dropped by the maintainer (2026-12-17, D-028 amended): textures come from the user or from agents, the engine generates none.

**3C — Export and quality**
- [x] 3.8 Layer composition (solid, material, annotations) and PNG/TIFF export.
- [x] 3.9 PDF overlay export (ADR 0002): vector Multiply fills by incremental update, raster overlay with soft mask for textures and for areas without a faithful outline; reopen and alignment validation.
- [x] 3.10 Quality validation reports: boundary safety and line preservation, measured per pixel class (QUALITY_METRICS).

**3D — Interface**
- [x] 3.11 CLI `paint`, `undo`, `redo`, `history` and `export` commands (`--json`). MCP paint tools follow in Phase 4.

## Phase 4 — Agent interfaces

Goal: an MCP client completes a sample colouring workflow without touching pixels (ROADMAP Phase 4; ADR 0006, D-024, D-027). A Codex review follows each stage.

**4A — Agent painting**
- [x] 4.1 MCP painting tools on the ADR 0006 contract: `paint_solid`, `paint_material`, `undo`, `redo`, `get_history`, `list_materials`, `get_scale`/`set_scale`, `get_painted_preview` (in memory, with legend and quality report), `export` (PNG/TIFF/PDF into `exports/` with a validated stem). Agent actor throughout; D-024 refusals returned as structured errors; `expected_revision` on every write.
- [x] 4.2 Batch paints: several paints in one call, checked together and recorded as consecutive operations at one expected revision, all or nothing.
- [x] 4.3 Material import for agents within the root (no path arguments; ADR 0006): the agent fetches textures with its own tools into the project's `inbox/` folder (maintainer decision 2026-12-17); the engine imports from there only.
- [x] 4.4 `protect` operation (PROJECT_SPEC §5.6): user-marked areas no paint may cover. New operation type, so a file-format addition; design note first.

**4B — Contract and tests**
- [x] 4.5 CLI and MCP contract documentation (`docs/CLI.md`, `docs/MCP.md`): commands, tools, JSON shapes, error kinds, exit codes; compact responses reviewed.
- [x] 4.6 End-to-end agent workflow test: a scripted JSON-RPC session (open, analyze, list, preview, paint, refused unapproved paint, undo, quality, export) against fixtures.

**4C — Agent run feedback (maintainer, 2026-12-18)**
- [x] 4.7 The agent decides (D-024 amendment): agents paint any region; `list_regions` lists fragments by default; new `get_detail_view` close-up with every region's id (children and fragments included, large regions cut by the box labelled too); `analyze_page` takes `min_area_pt2` so stair treads and chairs become regions; MCP instructions rewritten.
- [x] 4.8 No text on deliverables: `export` refuses the `annotations` layer, the painted preview shows the export by default, the instructions forbid titles, legends, scale bars and presentation copies.
- [x] 4.9 Contract fixes from the run: `undo`/`redo` take `count` (a whole batch in one call); `define_material` and `set_scale` report the project `revision`.
- [x] 4.10 Reference plans: five hand-approved painted plans in `testpdfs/*_Boyali*.pdf` (no unpainted sources). House style written to `docs/PAINTING_STYLE.md` (greyscale, value hierarchy, furniture painted, nothing added) and summarised in the MCP instructions. A per-region comparison needs unpainted sources; `ezgi_cati_1-50_A1_Boyali.pdf` is the roof plan, not the terrace in `ezgi-cati.pdf`.
- [x] 4.11 Neutral linework: previews and PNG/TIFF were already grey; the PDF export now first covers each painted page with white in the `/Saturation` blend mode, so coloured CAD pens become the grey of their luminosity (the check compares against the same grey reference). Lines are grey, not forced to black; `ink: "original"` keeps the CAD colours.
- [x] 4.13 Smooth paint edges: paint grows up to `dpi/75` pixels into the ink around it (never onto paper, after protection), so the pixel steps of slanted and curved edges hide under the lines instead of leaving white notches next to the PDF's thinner vector lines; line contrast measures the floor on paper only. Quality goldens re-blessed (ink preserved 0.28 -> 0.54, room success 0.831 -> 0.838, no spill).
- [x] 4.12 Cut walls (2026-12-20, `segment/3`, `crates/planpaint-vision/src/ink.rs`): thick ink becomes paintable **ink regions** (`state: "ink"`; the stored region record gains `ink: true`, written only when set, so older records read unchanged). Ink plus dropped cells too thin to hold the test square (hatch slivers) is opened with a square of 4 pt (`INK_MIN_CPT`, a 7 cm wall at 1:50); each piece of at least the minimum area becomes a region, numbered after the free-space regions (their ids are unchanged). A dropped cell that holds the square (a chair seat, a basin) stays paper, so small symbols do not turn solid. Ink regions are outside containment: never a room, parent or child, so painting a room never paints its columns. Painting them 48,48,48 keeps the hatch visible (Multiply). On `ezgi-cati`: the escape-stair and shaft walls and all columns are ink regions; room metrics unchanged (mean IoU 0.993). Limitations: dense symbols (planters, bar posts, people figures, a stair handrail) also become ink regions, about 20 on `ezgi-cati`, left to the agent; walls thinner than 4 pt (10 cm at 1:100) and 45° walls thinner than 5.7 pt are not found.
- [ ] Later: soft drop shadows under furniture and walls; pattern offset; contrast metric on narrow strips.

## Vision follow-ups (after Phase 4)

Agreed with the maintainer on 2026-12-17: the room-splitting errors found in 2.11 are fixed after Phase 4, measured against the maintainer's labelled truth for `ezgi-cati.pdf` and the fixture goldens.
- [x] V.1 Door-swing arcs and stair treads no longer split rooms (`planpaint-vision/segment/2`, `crates/planpaint-vision/src/merge.rs`): after small regions are dropped, a quarter-disc region joins the larger, off-border neighbour it shares the longest thin line (≤ 1.5 pt) with; runs of ≥ 3 equal strip cells no wider than a tread (18 pt) form a stair, merged only with evidence (two runs of ≥ 4 cells, a run of ≥ 8, or a landing joining two flights); a landing or well that ends two runs which do not touch each other joins them when it is no larger than the stair. Pairs a barrier separates are never grouped, directly or through other regions; merged-away ids stay with area 0. `ezgi-cati`: mean IoU 0.931 -> 0.993, fragments 37 -> 1, no merges; banyo, merdiven, oda-171 and ic-alan-17 whole. Fixture goldens unchanged except the version string. Codex review (`docs/CODEX_V1_REVIEW.md`): 4 High and 3 more from the fix check, fixed; one barrier edge case (L-shaped seal) in the backlog. Still open: 398 (a fixture against the wall of 397) is its own region; the synthetic apartment fixture keeps its 58-fragment room.
- [x] V.2 Gap proposals must meet the ink square at both ends (`planpaint-vision/confidence/2`, `square_ends`): stepping a few pixels perpendicular to the cut from each end must stay on the region's own pixels, so a cut that slants across a wall face (an open-plan neck between offset walls) is dropped. The false barrier in `ezgi-cati` region 17 is gone (region 17 is a candidate, 0 proposals); doorways between wall ends are still proposed. Corner-to-corner 45° necks are still proposed (ambiguous).

## Painting quality (Q phases, agreed 2026-12-20)

The maintainer put Phase 5 (beta packaging) on hold: the goal is consistent, higher-quality painting. Review findings and plan:
- **Q1 Clean edges** (engine, independent of the agent)
  - [x] Q1.1 Paper pockets: unpainted paper slivers too small to be regions and too thin to hold a `(2·r+1)²` square (`r = dpi/75`), bordering exactly one paint, take that paint at composition (`planpaint_raster::compose::fill_pockets`, after the bleed into ink; never protected pixels, never pockets between two paints, at most 100 pt²). Removes the white specks and halos around chairs, tables and double lines, and the hairline gaps a 150 dpi mask leaves along its edges at 300 dpi. On `ezgi-cati` (terrace painted, furniture excluded): 1 314 pixels at 150 dpi and 16 293 at 300 dpi were white specks; chair seats and table tops stay white.
  - [x] Q1.2 Export resolution: PNG, TIFF and PDF exports without `dpi` compose at 300 dpi (`EXPORT_MIN_DPI`), lowered so the page fits the memory budget (an A1 sheet: 263 dpi, PNG 6 s, PDF 11 s and aligned; at 300 dpi the PDF needed 1.3 GB and was refused) but never below the analysis resolution, so the PDF outline steps are 0.085 mm instead of 0.17 mm and edges are refined against the page at print resolution. Previews keep the analysis resolution.
- [x] **Q2 Region kinds** (`confidence/4`): every assessed region has a `kind` hint: `room` (top-level space), `stair` (treads and landings merged by V.1, now flagged `stair` in the stored region record, written only when set; or a room whose words name a stair or landing: merdiven, sahanlık, stair, landing), `furniture` (inside another region: furniture, fixtures), `strip` (thin top-level: wall cavity, parapet band, sill, threshold), `wall` (ink of at least 500 pt², or a solid block of at least 150 pt² and 8 pt thick: cut walls, columns), `symbol` (other ink: planters, posts, figures, handrails). `list_regions` filters by `kinds` and the analysis header counts them; the agent instructions ask for one treatment per kind. On `ezgi-cati`: 3 stairs (main stair, escape stair, intermediate landing), 6 walls (the WC pan is the one false wall), 55 furniture, 41 strips, 14 rooms, 19 symbols. Overview colouring by kind is left for Q3.
- [x] **Q3 Style in the engine** (2026-12-21): Style 3 and Style 2 are data in `crates/planpaint/src/style.rs` (surfaces with ambientCG asset, target tone, tile size, opacity, grain; kinds room → floor-room, stair → stair, wall → column). `Engine::apply_style` (MCP `list_styles`/`apply_style`, CLI `styles`/`style`) paints an analysis in one write (≤ 500 paints, children excluded so furniture keeps its own surface; `dry_run`), reports `missing` textures painted in their flat target colour and `unassigned` regions by kind. Pattern settings gain `tone` (texture mean moved to the target, variation kept, scaled down only to avoid clipping the 1st–99th percentiles) and `grain` (texture width axis along the paint's principal axis; a grain surface is one paint per region); both are stored only when set. On `ezgi-cati` with the maintainer's ambientCG textures: one call of 31 paints (32 chairs, 19 tables and benches, counters, shelves, floors, parapets, columns, stairs). Not done: the Marble005 two-tone checker, overview colouring by kind, splitting a paint's mask per region for grain when the agent names several regions in one `paint_material`.
- [x] **Q4 Delivery checks** (2026-12-21, `planpaint/delivery/1`, `crates/planpaint/src/delivery.rs`): `Engine::delivery_check` (CLI `check`, MCP `check_delivery`) measures the painted grid at the analysis resolution against the newest analysis of the page: unpainted rooms, stairs and walls of at least 200 pt² and every unpainted piece of furniture (a region counts painted at ≥ 50 % visible paint, protected at ≥ 50 % protection); white islands, small unpainted paper shapes of 15 to 2000 pt² and at least 2 pt across that are not regions and have ≥ 60 % paint in a ring 3 pt out (stools and treads below the minimum area); stairs painted with more than one fill; the fills each kind uses. On `ezgi-cati` the Style 3 run with the default minimum area reported 18 white islands (8 bar stools, escape-stair treads cut by the walking line) and two furniture regions; repainted with `analyze --min-area 20` (new CLI option) only the two ambiguous regions remain (centre of the round tower, a figure base). Fixes from the maintainer's review of the same run: lift shafts and cars are flat dark grey 96,99,101 in both profiles (never wood); WC pans and basins are `sanitary`; `apply_style` paints thin strips (≤ 18 pt, ≤ 300 pt²) inside a stair's box with the stair, so treads cut apart by a walking-line arrow are not left white. Treads of the same flight just outside the stair's box join too: a thin strip touching a taken tread (gap ≤ 1.5 pt) and within 30 % of its size, repeated (on `ezgi-cati` the 8 middle treads of the escape stair). Full run on `ezgi-cati` (release build): painting 3.5 s, check 0.7 s, PDF 5.8 s.
- **Q5 Remaining segmentation**
  - [x] Q5.1 (2026-12-21, `segment/4`): the default minimum area is 20 pt² (was 100), so stools and stair treads are regions; ink regions keep a minimum of 100 pt² (`INK_MIN_AREA_PT2`, `Params::ink_min_area`) so letters and line ends do not become symbols (at 20 the BEDROOM label of the apartment fixture fell into a letter region). A door swing now merges when its contact is twice that of any other neighbour at least as large as the swing: the door-leaf sliver kept at 20 pt² no longer blocks it (banyo stayed whole). `ezgi-cati`: mean IoU 0.993 unchanged, candidates 58 -> 119; fixtures: apartment (thr32) mean IoU 0.7772 -> 0.7774, quality room success 0.8384 -> 0.8387; goldens re-blessed.
  - [x] Q5.2 (2026-12-21, `segment/5`, `crates/planpaint-vision/src/doors.rs`): doorways close along the wall line. `analyze` reads the page's vector evidence; every drawn swing arc (≥ 4 flattened points) whose open end meets a straight leaf (line or thin rectangle, within 2.5 pt) gives a barrier from the hinge (the leaf's far end the arc turns around most evenly) to the arc's closed end, 2.5 pt past both, when the leaf is 12 to 120 pt, the two radii within 3:4 of each other (door blocks scaled unevenly), 60° to 105° apart and the arc bulges away from the hinge. Curved walls and rounded furniture have no leaf and are left alone. The barriers are derived from the PDF and the algorithm version, not stored as the analysis's barriers; previews of a `segment/5` analysis draw them too. The swing then belongs to the room it opens into (V.1 merges it there), as the maintainer asked on plan 09 of the Frej set (2026-12-21), where the manual barriers are no longer needed. `ezgi-cati`: 3 doorways closed, mean IoU 0.993 unchanged, no merges. Apartment fixtures: the living room no longer leaks through the bath door into the hatched bath (room success 0.8387 -> 0.8178 because that leak counted as painted bath); quality goldens re-blessed. Hidden optional content is still extracted, so a door on a hidden layer closes its opening too.
  - [x] Q5.3 (2026-12-21, `confidence/5`): a region whose own pixels are under 1/20 of its cell (itself and what it encloses) is a ring: kind `strip`, never `room`. A strip, wall or symbol does not hold rooms: a region whose ancestors are all such is a `room` (or `strip` when thin), not `furniture`. On Frej plan 01 the outer wall drawn as two lines left a hairline ring around the floor, so all 1 226 regions were its furniture and `apply_style` could not paint the plan (more than 500 paints); now 54 rooms, 90 furniture, the hatch cells strips, and Style 3 paints it in one call. Plan 09 is unchanged.
  - [x] Q5.4 (2026-12-21): a PDF export without `dpi` that does not fit its texture images beside the composition steps its resolution down by 15 % at a time (never below the analysis resolution) instead of failing; an explicit `dpi` still fails. The bohem plan 09 (16 texture images on A1) exports at 223 dpi without `--dpi 200`. A paint with no regions is an input error ("name at least one region"), not an engine error.
  - [x] Fixes from the review of `docs/DESKTOP_GUI_PLAN.md` (2026-12-21): MCP `export` accepts its `ink` argument (it was refused as unknown); the duplicate `planpaint-pdf-export` workspace member is gone; a NUL byte in this file is now `\0`; CLI `analyze` counts ink regions in its summary; unit tests for `ink_min_area` and the door-leaf sliver (Q5.1).
  - Codex review of Q5.2–Q5.4 (`docs/CODEX_Q5_REVIEW.md`): 8 High, 5 fixed (preview replay for `segment/5`+, bounded door search, leaves in the arc's own path, overview cells inside rings, budget retry around `prepare`); 3 in the backlog below.
  - Open (backlog after Q5, maintainer decision): door barriers from clipped or hidden door symbols, and no jamb-contact check (Codex Q5 #4); decoded textures not charged in the PDF overlay budget (#7); the PDF step-down floor should be the highest dpi among active paint analyses (#8); openings without a drawn door (open passages, archways) still join their rooms; gap proposals cover some; cabinet against a wall (oda-397), small symbols as ink regions, thin walls at 1:100; an ink region can join a WC pan with the walls of a shaft (`ezgi-cati` region 689 at the default minimum area), so the pan is painted as a column; V.1 stair merge misses runs of three cut by a walking line; Hollow double-line walls (two thin lines with paper between) and glazing lines are `strip` regions, not `wall`: on `ezgi-cati` the maintainer marked 20 such strips as interior walls and 2 as glazing (2026-12-21); a wall/glazing hint for strips is open.

**Backlog from Phase 2**
- Codex V.1 partial item: a barrier sealing an L-shaped opening that no scan line crosses is not recorded as separating the two regions.
- Codex 2E partial items: link swaps during a tool call; segmentation buffers before the component cap (before public beta).

## Desktop GUI (Phase 6, started 2026-12-21)

The maintainer started the GUI before Phase 5 (D-025 amendment, 2026-12-21). Plan, APIs and acceptance criteria: `docs/DESKTOP_GUI_PLAN.md`.
- **G0 Engine readiness**
  - [x] G0.1 (2026-12-21, `crates/planpaint/src/view.rs`) `region_view` loads a stored analysis once into a `RegionView` (no PDFium): `hit_test` at a page point (the deepest region), `ancestors` (what repeated clicks walk through), `hit_test_rect` (inside or touching; an empty box selects nothing), `outline` in page points along pixel edges, own pixels or with the regions it encloses, refused above 1 000 000 edges. Kind filters stay in the client, which has the region report.
  - [x] G0.2 (2026-12-21, `crates/planpaint/src/job.rs`) `Job`: a cancel flag and stage events (`rendering`, `segmenting`, `assessing`, `saving`, `composing`, `exporting`, `checking`). A client runs engine calls inside `job.run(...)`; the job is scoped to that thread, so no engine signature changed. Checkpoints at every stage, inside PDFium rendering, and before an analysis is saved or an export written; a cancelled job fails with the new error kind `cancelled` and publishes nothing (test: cancelled before start, while segmenting, before saving, while checking an export).
  - [x] G0.3 (2026-12-21, changed scope, `crates/planpaint/src/tiles.rs`): `Engine::page_source` keeps the project's PDF open and `PageSource::tile` renders any window of the page at any dpi (colour, or neutral grey ink), up to 4096 px a side; tiles match the whole render (test: four uneven tiles, under 0.1 % of pixels differ at seams). Composing paint per tile was dropped: bleed and pocket filling look past a tile's edge, so the viewport draws paint over the drawing tiles itself from the label map and the paint list, and exact previews and exports keep `compose_layers`.
  - [x] G0.4 (2026-12-22) Label maps decode row by row into the label buffer: the peak is 4 bytes a pixel instead of 8 (CODEX_4A_REVIEW #7, "decode labels incrementally"). `load_analysis_budget` checks label map and region storage against the caller's budget before allocating; `replay` and `replay_protection` pass the composition budget through to label map loading.
  - [x] G0.5 (2026-12-21) Pattern offset: CLI `paint --offset DX,DY` and MCP `paint_material` / `paint_batch` `offset_m: [dx, dy]` (metres) override the material's default; the composition already applied it.
  - [x] G0.6 (2026-12-21) CLI `paint` and `export` report usage errors (colour or material missing or both, bad colour, pattern options with a colour, unknown format) before PDFium starts, so the usage tests pass without `PLANPAINT_PDFIUM_DLL` (the earlier "needs --color or --material" check failed without it). `xtask`: `planpaint-desktop` may depend on `planpaint` only.
  - Codex review (`docs/CODEX_G0_REVIEW.md`): 5 High; 3 fixed (checkpoint before PNG/TIFF writes, documents closed when a callback panics, interlaced label maps), 1 declined (a started commit completes, ADR 0004), 1 documented (one `PageSource` per viewer).
  - Measured on Frej plan 09 (A1, release build, 2026-12-21): `region_view` 156 ms (4967 x 3508 labels); 10 000 hit tests 0.2 ms; outline of the corridor with its furniture 35 ms (481 rings); touching box over the page 7 ms (648 regions); opening the page 22 ms; a 1024 px drawing tile 25–50 ms at 72–300 dpi; the whole page at 72 dpi 84 ms. Fast enough for a tiled viewport with hover (G1).
- **G1** Viewport prototype and D-009 (started 2026-12-21)
  - [x] G1.1 `apps/planpaint-desktop` (eframe 0.38 + wgpu 30): drawing tiles on an engine thread by zoom level, coarse backdrop, LRU cap; zoom at the cursor, pan; hover outline, click to select and again for the parent; painted preview layer; Turkish-aware search of plan words; `--bench`, `--warp`.
  - [x] G1.2 Measurements on plan 09 and ezgi, recorded in ADR 0007 (proposed). Software adapter (WARP): overdraw cut to one layer, CPU per frame 3.9 s -> 0.9 s.
  - [x] G1.3 Manual check (maintainer, 2026-12-21): Turkish text typed into the search box finds the regions on ezgi.
  - [x] G1.4 ADR 0007 accepted; D-009 ACCEPTED (egui + wgpu).
- **G2** Shell, projects, analysis, selection (started 2026-12-21)
  - [x] G2.1 Engine: `planpaint::analyses` (stored analyses with page, dpi, parameters, barriers) and `RegionView::labels` / `is_region` for screen-only boundaries.
  - [x] G2.2 App split into modules (`engine`, `viewport`, `selection`, `settings`, `app`); `rfd` for file dialogs (MIT).
  - [x] G2.3 Start screen: projects folder (remembered in `%APPDATA%\PlanPaint\desktop.txt`), its projects, recent projects, new project from a PDF (dialog or drop), open a project folder.
  - [x] G2.4 Analyze panel: revision switcher, dpi, minimum area (default 20 pt²), barriers drawn on the canvas (Shift snaps; right-click deletes) and listed, analyze with stages and cancel.
  - [x] G2.5 Selection: click, repeated click walks to the parent, Shift toggles, Ctrl removes, box (left to right: inside, right to left: touching); region list with kind, state and word filters, select shown, click to zoom.
  - [x] G2.6 Layers: drawing, paint, region boundaries and ids (screen only), barriers, proposals.
  - [x] G2.7 (2026-12-22) Maintainer walkthrough on both test plans (open a PDF, analyse, select by click, box and list).
- **G3** Painting, styles, scale, checks, export (started 2026-12-21)
  - [x] G3.1 Engine tasks: the UI hands a closure to the engine thread (`Cmd::Run`, optional `Job` with cancel); after a write the history, materials, scale, protection and the paint layer reload.
  - [x] G3.2 Paint tab: colour (picker, hex, opacity, recent colours), child policy, material with pattern settings (scale, rotation, offset, opacity, tone, grain, blend), offset by dragging on the canvas, define a material from a chosen or dropped texture (ambientCG names shortened). A grain material is one paint per region (each turns along its own long side); batches of at most `MAX_BATCH`.
  - [x] G3.3 Protection: protect and unprotect the selection; protected regions hatched on the canvas (screen only).
  - [x] G3.4 Style tab: profile, per-kind overrides, surfaces assigned to the selection, assignments loaded from and saved to `.groups` files (`surface<TAB>id,...`), dry run listing paints per surface, missing textures (one-click define from a texture library folder) and unassigned regions, then apply.
  - [x] G3.5 Scale tab: 1:20, 1:50, 1:100, 1:200, scale notes found on the plan, two-click calibration with a real length; areas shown in m² once the page has a scale.
  - [x] G3.6 History tab: user and agent operations, undone ones struck through; undo and redo (Ctrl+Z, Ctrl+Y), undo back to an operation by count.
  - [x] G3.7 Check tab: delivery check with unpainted regions, multi-fill kinds and white islands; a click zooms to the problem and selects or outlines it.
  - [x] G3.8 Export tab: PDF (neutral or original ink, dpi shown, alignment summary), PNG or TIFF (dpi, layers, quality report), "show in folder". Never annotations.
  - [x] G3.9 Fix: barrier and box drags keep their start in page points from the press position, so zooming or panning during a drag no longer moves the start.
  - [x] G3.10 (2026-12-22) Maintainer walkthrough (done-when): Frej plan 09 painted to the bohem result and exported from the GUI only, delivery check ok. Prepared project and guide: `D:\planpaint-projeler\frej-09-g3\G3-deneme.md` (the bohem analysis copied in: today's `segment/5` splits plan 09 into 7498 regions instead of 7488, so region ids differ).
- **G4** Barriers and manual shapes (started 2026-12-22)
  - [x] G4.1 ADR 0008 (proposed): rectangles and simple polygons in page points; `create_shape`, `transform_shape`, `delete_shape`; paints and protection name `shapes` instead of regions; shape paints follow the current outline and compose above region paints by z order; agents may not move or delete a user's shape.
  - [x] G4.2 Domain and store: `ManualShape`, `ShapeGeometry` (at most 1024 points; crossing edges, repeated points and fold-backs refused), the three operations and the optional `shapes` parameter; old lines load unchanged and region paints are written as before.
  - [x] G4.3 Raster: `polygon_mask` (even-odd at pixel centres) and `union`. Facade: `shapes`, `create_shape`, `transform_shape`, `delete_shape`, `protect_shapes`, `PaintRequest::Shape`; replay draws shape masks on the composition's own grid, so previews, PNG/TIFF/PDF exports, protection and the delivery check all see them (test `tests/shapes.rs`: paint, move, protect, PDF alignment, delete, undo, agent refusal).
  - [x] G4.4 Desktop: rectangle tool (Shift: square) and polygon tool (close on the first point, Enter or double click; Backspace; Shift 0°/45°/90°; snap to shape corners and region edges; crossing polygons refused), shapes drawn and selected above regions, Shape tab (list, name, z order, exact x, y, width, height in pt or m, delete), Paint tab paints and protects selected shapes; Barrier tool accepts a dashed gap proposal with a click.
  - [x] G4.5 Barriers in `history.jsonl`: `AddBarrier`, `RemoveBarrier`, `ClearBarriers` as history operations with undo/redo. Facade `page_barriers`, `add_barrier`, `remove_barrier`, `clear_barriers`. Desktop reads barriers from history; CLI `barrier` sub-command (add, remove, clear, list). Store round-trip and replay tests.
  - [x] G4.6 (2026-12-22) MCP: `list_regions` includes shapes; `list_shapes`, `paint_shape_solid`, `paint_shape_material`, `protect_shapes` tools; `paint_batch` accepts `shape_solid` and `shape_material` types.
  - [x] G4.7 (2026-12-22) Maintainer walkthrough: draw, paint, move, undo and export shapes.
  - Codex review (`docs/CODEX_G4_REVIEW.md`): 9 High; 6 fixed (PDF pages of shape paints, shape ids and owners checked in the store under the lock, protected shapes out of agents' reach, one bounded mask buffer, polygons capped at 1024 points, z orders kept per shape), 3 backlog (ink bleed into protected ink, grain axis of near-square shapes across grids, protection overlay drawn from the replayed mask).
- **G5 — Editing shapes** (started 2026-12-22):
  - [x] G5.1 (2026-12-22) Move shapes: drag selected shapes on canvas, Shift locks axis, arrow keys ±1 pt (Shift: 10, Ctrl: 0.25); one `transform_shape` per drag.
  - [x] G5.2 (2026-12-22) Resize rectangles: 8 handles (corners + edge midpoints) with white square indicators; drag resizes, Shift keeps aspect ratio.
  - [x] G5.3 (2026-12-22) Edit polygon vertices: drag a vertex, double-click an edge to insert one, Del to delete selected shapes.
  - [x] G5.4 (2026-12-22) Z-order: "⬆ Öne" / "⬇ Arkaya" buttons in the shape inspector panel.
  - [x] G5.5 (2026-12-22) Duplicate: Ctrl+D on canvas and "⎘ Kopyala" button in inspector; offsets by 10 pt.
  - [x] G5.6 (2026-12-22) Maintainer walkthrough: move, resize, vertex-edit, z-order and duplicate tested and confirmed.
- **G6 — Agent connection and live sync** (started 2026-12-22):
  - [x] G6.1 (2026-12-22) File polling and auto-reload: `project.json` mtime checked every 500 ms; on change, `reload_studio` refreshes history, materials, scale, barriers, shapes, protection; paint layer re-requested; status bar shows agent operation count and revision.
  - [x] G6.2 (2026-12-22) Status bar notification: external changes show "Agent: N işlem (rev R)" for agent operations; general "Dış değişiklik (rev R)" otherwise.
  - [x] G6.3 (2026-12-22) Stale lock recovery: `stale_lock_pid` reads the PID from `project.lock`, checks if the process is alive; status bar shows "Eski kilit (pid N)" with a "Kaldır" button.
  - [x] G6.4 (2026-12-22) Conflict handling: on write errors containing "revision" or "lock", reload studio and update known mtime so the user sees the current state.
  - [x] G6.5 (2026-12-22) Agent tab: "⚡ Agent" in the left panel; shows ready-to-copy MCP connection commands/JSON for Claude Code, Claude Desktop and Cursor; agent permission summary.
  - [x] G6.6 (2026-12-22) Maintainer walkthrough: CLI paint on frej-test, desktop picked up external change within 500 ms, region painted and visible live.
- **G7 — Hardening and packaging** (started 2026-12-22):
  - [x] G7.1 (2026-12-22) Release profile: LTO thin, codegen-units=1, strip, panic=abort, opt-level=z. Desktop 18→8.7 MB, CLI 5→2.6 MB, MCP 5.4→2.7 MB.
  - [x] G7.2 (2026-12-22) Dynamic memory budget: `system_budget_bytes()` queries physical RAM via wmic, returns 50% clamped to [512 MiB, 4 GiB]. Desktop and engine use it.
  - [x] G7.3 (2026-12-22) Stability: `catch_unwind` on engine Cmd::Run tasks; `desktop.lock` with PID for single-instance; clean shutdown in Drop.
  - [x] G7.4 (2026-12-22) Dynamic tile cache: MAX_TILES computed from system budget, clamped [64, 512].
  - [x] G7.5 (2026-12-22) Exe icon and version: winresource embeds planpaint.ico and metadata.
  - [x] G7.6 (2026-12-22) Portable zip: `cargo xtask package` builds release and creates 9.9 MB zip with all binaries + pdfium.dll.
  - [x] G7.7 (2026-12-22) CI: release.yml workflow (tag→GitHub Release), binary size tracking in ci.yml.

## Task reporting format

For each completed task, record:
- What changed.
- Files/modules changed.
- Tests run and results.
- Known limitations.
- Follow-up tasks.
- Any architecture decision affected.

## Completed task log

### 0.1 + 0.2 — Repository hygiene and decision recording (2026-12-16)
- **Changed:** git repository initialized; `.gitignore` allows fixture files under `tests/fixtures/`; added `AGENTS.md` and `CLAUDE.md` pointers; canonical reading list in `AI_WORKFLOW.md`; README/CONTRIBUTING link to it; status moved out of TASKS; spec §5.2/§5.5/§5.7/§8 and FILE_FORMATS updated per approved review items; `DECISIONS.md` updated (D-007, D-013, D-014, D-016 to D-026); `docs/adr/README.md` added.
- **Tests:** none (documentation only).
- **Limitations:** ADRs for D-017 to D-021 still to be written with Phase 0 evidence.
- **Follow-up:** task 0.3. (Rust 1.100.1 installed on the dev machine 2026-12-16.)

### 0.3 — Workspace skeleton and synthetic fixture generator (2026-12-16)
- **Changed:** root `Cargo.toml` (workspace, edition 2024, `unsafe_code` forbidden, clippy warnings), `rust-toolchain.toml` (stable + rustfmt/clippy), `spikes/README.md`, new dev-only crate `crates/planpaint-testkit`:
  - `geometry` — `PagePoint`, `Polygon` in canonical page space.
  - `page` — `PageSetup`, MediaBox/CropBox, `/Rotate`, `/UserUnit`, canonical → PDF user space transform (D-017 prototype).
  - `scene` — walls, rooms, openings with door swings, furniture, hatches, text; validation.
  - `pdf` — minimal deterministic PDF writer (uncompressed, no timestamps), optional-content layer support.
  - `raster` — exact ground-truth label maps (outside 0, wall 1, rooms 2.., ignore 65535), pixel-centre convention.
  - `truth` — `*.truth.json` schema (`planpaint-fixture-truth` v1).
  - `fixtures` — catalog of 11 fixtures: `basic-two-rooms`, `apartment` and 9 page variants (rot90/180/270, cropbox, userunit2, white-bg, ocg-visible, ocg-hidden, combined).
  - `bin/planpaint-fixtures` — writes PDF, truth JSON, 16-bit label maps, and colour previews (default `target/fixtures`, DPI 72 and 150).
- **Dependencies:** `png` (label-map and preview PNGs), `serde` + `serde_json` (truth JSON). All MIT/Apache-2.0, pure Rust (D-016). No PDF library: the writer is ~250 lines.
- **Tests:** `cargo fmt --all --check` OK; `cargo clippy --all-targets -- -D warnings` OK; `cargo test`: 21 passed (13 unit, 8 integration): PDF structure (xref offsets, `/Length`, trailer), determinism (byte-identical PDF/PNG/JSON), exact room areas at 72 dpi (no wall/opening overlap), identical ground truth across all page variants, room labels inside their rooms, page attributes written as declared, transform round-trip and CropBox corner mapping for all rotations/UserUnits/margins.
- **Visual check:** label-map preview of `apartment` inspected: 5 rooms, walls, 5 openings as expected. The PDFs themselves were **not** rendered (no renderer on the machine yet).
- **Limitations:** the `/Rotate` direction assumption (clockwise) and PDF render output are unverified until 0.4; text bounding boxes are not in the truth (only baseline start and size); no curved/irregular walls or hatched walls yet; fixtures only cover A4/A3.
- **Follow-up:** 0.4 — render all fixtures with PDFium and compare against ground truth.
- **Decisions affected:** none changed; provides the test bed for D-013, D-017, D-018, D-026.

### 0.4 — PDFium spike (2026-12-16)
- **Changed:** new throwaway crate `spikes/pdfium-render` (workspace member, not a default member, so `cargo test` never needs PDFium). Commands `fixtures`, `tiles`, `extract`, `bench`. Full report: `spikes/pdfium-render/RESULTS.md`.
- **Dependencies (spike only):** `pdfium-render =0.9.7` (features `pdfium_8179`, `thread_safe`), `lopdf 0.48` (reads `/UserUnit`), `windows-sys` (peak memory), `png`, `serde`, `serde_json`. PDFium binary `bblanchon/pdfium-binaries chromium/8179` win-x64, SHA-256 verified, stored outside the repo under `%LOCALAPPDATA%\planpaint-dev\pdfium\`. All permissive (D-016).
- **Tests:** `cargo fmt --all` OK; `cargo clippy -p spike-pdfium-render --all-targets -- -D warnings` OK; `cargo test` (default members) 21 passed. Spike runs: 11 fixtures × 72/150 dpi × 3 render modes; tiling 48 comparisons; extraction on 10 variants; benchmark 19 cells × 3 fresh-process reps (57 samples, 3 expected failures).
- **Findings:**
  1. Rotation (clockwise `/Rotate` confirmed), CropBox, white background and OCG default view all render correctly with the matrix path.
  2. PDFium ignores `/UserUnit` (CX-05 confirmed); reading it with lopdf and applying it fixes the render exactly.
  3. Use `FPDF_RenderPageBitmapWithMatrix` with `k = UserUnit·dpi/72`. Fit mode adds a rounding scale error. The truncation hypothesis was rejected. PDFium snaps fill edges to whole pixels (< 0.5 px).
  4. **New:** tiled output is deterministic but not bit-identical to whole-page output. There are rare 1 px edge flips that depend on tile offset, and a halo does not fix them. The tile grid must be part of the render profile.
  5. A0 at 600 dpi cannot be a single bitmap (2.23 GB > ~2³¹ limit). Tiled peak memory stays at ~30 MiB on every sheet size and DPI. Whole-page peak is about the bitmap size.
  6. Text and path extraction are exact (0.0000 pt origin error through all transforms), but hidden OCG content is still extracted (CX-11).
- **Limitations:** synthetic content only; one machine/build; no multi-thread stress test; DLL checksum not verified at load time; real-plan comparison (CX-01) still open.
- **Follow-up:** 0.5 (coordinate spike) can build on the verified transform; D-013 ready for maintainer acceptance; render profile must include tile grid (D-019/D-020); D-026 analysis DPI to be decided in 0.7.
- **Decisions affected:** evidence for D-013, D-017, D-026; none changed.
- **Review:** `docs/CODEX_0.4_RESULTS_REVIEW.md` corrected R3/R4/R5/R7 and found the benchmark ran `matrix-comp` (fixed). D-013 stays PROPOSED. Corrections are at the top of RESULTS.md.

### 0.5 — Coordinate spike (2026-12-16)
- **Changed:** new crate `spikes/coordinates` (`spike-coordinates`): typed `Point<S>`/`Affine<From, To>` (Page, PdfUser, Raster, Tile), `PageGeometry` (box normalization, CropBox ∩ MediaBox, Rotate normalization, UserUnit), `RasterGrid` (pixel-centre convention), `Window` (tiles with one global transform), and a lopdf page-geometry reader with page-tree inheritance. Also added 7 edge-case PDFs and a `geometry` command in `spike-pdfium-render` that cross-checks against PDFium. Report: `spikes/coordinates/RESULTS.md`.
- **Dependencies:** none new (`lopdf` already approved in 0.4). Root `Cargo.toml` adds the member and a dev `opt-level` for the spike.
- **Tests:** `cargo clippy -D warnings` OK for all crates; `cargo test -p spike-coordinates` 16 passed: 5 unit, 9 integration, 2 compile-fail. Codex review (`docs/CODEX_0.5_REVIEW.md`, 3 High) fixed: tiny-UserUnit panic, circular tile tests, NaN false passes. Default `cargo test`: 21 passed.
- **Findings:**
  1. D-017 agrees across the testkit table, the composed derivation, PDFium geometry, and the 0.4 render/text results. Round trips < 10⁻¹² and PDFium shows 0 mismatches on 22 pages.
  2. PDFium silently accepts invalid pages: Rotate 45 → 0; CropBox outside MediaBox → 0×0; degenerate MediaBox → Letter. We reject these per page. That policy needs a decision in the D-017 ADR.
  3. The fixture writer quantizes boxes to 4 decimals (≤ 5·10⁻⁵ pt).
- **Limitations:** box geometry only (no form/annotation matrices); vector path coordinates not yet compared (Codex F03); synthetic PDFs only.
- **Follow-up:** 0.6 export spike uses `page_to_user` for overlay placement. 0.9 writes the D-017 ADR, including the invalid-page policy.
- **Decisions affected:** evidence for D-017; none changed.

### 0.6 — Export spike (2026-12-16)
- **Changed:** `spikes/pdfium-render/src/export.rs` (`export` command) and `EXPORT_RESULTS.md`. The command compares 4 methods plus a no-isolation ablation on 4 inputs, including a new "dirty graphics state" input, re-rendered with PDFium at 150 and 300 dpi.
- **Dependencies:** none new (uses lopdf `IncrementalDocument` and `spike-coordinates`).
- **Tests:** `cargo clippy -p spike-pdfium-render --all-targets -D warnings` OK. Every output re-parses and keeps its geometry.
- **Findings:**
  1. **Multiply overlay** written as `[q] + original + [Q] + paint` is correct on all inputs: 99.98% of room interiors and 99.91% of all room pixels have the right colour, with a ≤ 1 px PDFium edge band and doorway bleed. There is no spill outside rooms, all text remains extractable, the original bytes are a prefix of the output, and the file grows by about 700 B. Codex review (`docs/CODEX_0.6_REVIEW.md`, 3 High) corrected the metrics and added a soft-mask control.
  2. Without the q/Q isolation, only 21% of the paint is correct on the dirty-state input.
  3. **Underlay** fails on opaque white fills: 0.4% correct.
  4. **Raster overlay** is within 1/255 of the intended colour on the analysis grid, and its soft mask is verified; it is about 9× larger.
  5. **Full raster** loses all text and blurs lines.
- **Limitations:** PDFium is the only viewer checked; no signed, encrypted or annotated inputs; no PDF validator.
- **Follow-up:** check D-018 in other viewers (Acrobat, pdf.js, Preview) before accepting it; signed-PDF policy; 0.7 vision spike.
- **Decisions affected:** evidence for D-018 (the Multiply overlay default is supported); none changed.

### 0.7 — Vision spike (2026-12-16)
- **Changed:**
  - New crate `spikes/vision`: exact Euclidean distance transform, closing, deterministic labelling, regrow, containment hierarchy, and ground-truth scoring.
  - New commands in `spike-pdfium-render`: `vision [file.pdf]` and `probe <file.pdf>`.
  - `.gitignore` now ignores `/testpdfs/`, where the private plans live; they are never committed.
  - Report: `spikes/vision/RESULTS.md`.
- **Dependencies:** none new (`serde` only).
- **Tests:** `cargo clippy -D warnings` OK; `cargo test -p spike-vision` 4 passed. Codex review (`docs/CODEX_0.7_REVIEW.md`, 4 High) fixed: containment ordering, a merge metric that missed leaks, and overstated claims in RESULTS.md.
- **Findings:**
  1. Clean rooms are found with IoU 0.96–0.98, nearly independent of page transforms (≤ 5·10⁻⁵).
  2. Hatching splits BATH into 30 strips. On the real section about 1 200 regions were counted; this is a qualitative observation, since that drawing has no ground truth.
  3. Openings merge rooms (a plain wall gap; LIVING + BATH via a door-swing area), which needs barriers (TR-04).
  4. Closing (r > 0) did not improve any fixture score and costs 2–3×.
  5. An A0 page segments in 0.6 s at 100 dpi (178 MiB).
- **Limitations:** the only real input is a section, not a floor plan; no scanned PDFs; coarse parameter sweep.
- **Follow-up:** a vector-evidence step (stroke width, hatch and pattern objects, layers) to classify boundary lines before labelling (TR-01), and cell merging as a first-class operation (TR-03). A real floor-plan PDF is needed.
- **Decisions affected:** evidence for D-014 (Rust-native is sufficient for the raster part), D-026 (≤ 150 dpi analysis) and TR-01; none changed.

### 0.8 — Quality metrics and visual regression procedure (2026-12-16)
- **Changed:** `docs/QUALITY_METRICS.md` (proposal), drafted by Codex CLI read-only in parallel with 0.7, then reviewed by Claude. Additions from 0.7: fragmentation and region-count metrics, and an unlabelled regression class for private real plans.
- **Contents:**
  - metric definitions for detection (IoU, precision/recall, spill, door-gap leakage, merge, fragmentation, boundary F-score at 1 px) and for export (core, edge, doorway and ink classes, with exact counts and maximum error);
  - a dev-only API sketch in `planpaint-testkit`;
  - golden-file layout, render-profile identity, hash vs tolerance rules, and the golden update policy.
- **Tests:** none (definition task). The metric implementation lands in Phase 1 together with the detection code.
- **Decisions affected:** none; the boundary tolerance stays a diagnostic convention until representative labelled data exists.

### 0.9 — ADRs and decisions (2026-12-16)
- **Changed:**
  - `docs/adr/0001`–`0005` for D-017 to D-021. Claude wrote 0001, 0002 and 0005; Codex CLI drafted 0003 and 0004 read-only in parallel, and Claude reviewed them. Index in `docs/adr/README.md`.
  - `DECISIONS.md` updated.
  - `LICENSE-MIT`, `LICENSE-APACHE` (official text, SHA-256 `cfc7749b…d30`), `license = "MIT OR Apache-2.0"` in the workspace and every crate, and the README license section.
- **Maintainer decisions (2026-12-16):**
  - D-010: dual license MIT OR Apache-2.0. ACCEPTED.
  - D-012: Windows x64 first. ACCEPTED.
  - D-013: stays PROPOSED until F01, path coordinates and a real floor plan are resolved.
  - D-017 sub-decision: reject invalid pages explicitly. ACCEPTED.
- **Still Proposed:** ADRs 0001–0005. They await maintainer review; 0002 also needs a check in other viewers. D-009 stays deferred.
- **Tests:** none (documentation). `cargo test` unaffected.
- **Review:** Codex reviewed ADRs 0001, 0002 and 0005 (`docs/CODEX_ADR_REVIEW.md`, 4 High), and all four were fixed:
  - export now paints the replayed effective paint area, so protection and exclusions apply;
  - raster-fallback accuracy is stated per pixel class;
  - PNG/PDF agreement is defined by class tolerances, not as exact;
  - raster accuracy is separated from text-anchor accuracy.

### 0.10 — Phase 0 report (2026-12-16)
- **Changed:** `docs/PHASE0_REPORT.md`. ROADMAP Phase 1 and TASKS Phase 1 (1.1–1.10) were rewritten from the spike evidence and ADRs 0001–0005.
- **Tests:** none (documentation).
- **Follow-up:** the maintainer reviews ADRs 0001–0005 and provides a real floor-plan PDF; Phase 1 starts with 1.1.

### 1.10 — Vector-evidence experiment on a real plan (2026-12-16)
- **Changed:** `spikes/pdfium-render/src/layers.rs` (`layers` command: list OCGs; render chosen layer sets, segment, proxy metrics); `PLANPAINT_RENDER_FLAGS` for spike renders; `LAYERS_RESULTS.md`.
- **Input:** a real AutoCAD plan, plotted from the maintainer's open drawing via the AutoCAD MCP into `testpdfs/` (git-ignored).
- **Findings** (proxy metrics, no ground truth):
  1. Even with path anti-aliasing off, 71–73% of drawn pixels are mid-grey (coverage 32–127). This strongly suggests light CAD pen colours; at the 0.7 threshold of 50% almost nothing is enclosed.
  2. Threshold 32 encloses the main spaces (qualitative), but the proxies show both gains and merges, so its accuracy is unproven.
  3. Hiding CAD layers can remove real boundaries; blocks inherit their insert layer.
- **Consequence (hypotheses for Phase 2):** ink means "not background"; layers are user/agent-assigned hints; testkit needs grey and coloured hairline fixtures; one real plan needs labelled truth.
- **Review:** Codex (`docs/CODEX_1.10_REVIEW.md`, 4 High), all fixed: histogram denominator, room area including children, canonical anchor mapping, and overreaching claims.
- **Tests:** `cargo clippy -D warnings` OK. No ground truth for this plan; the metrics are proxies, and the preview observations are qualitative.

### 1.1 — Production workspace skeleton (2026-12-16)
- **Changed:**
  - Crates `planpaint-domain`, `planpaint-raster`, `planpaint-application`, `planpaint-pdf-pdfium` and `apps/planpaint-cli`. Each has only a doc comment stating its responsibility and allowed dependencies; there are no placeholder APIs.
  - `xtask check-deps`: the ADR 0005 dependency table, run over `cargo metadata`. Spike dependencies are forbidden, and testkit is allowed only as a dev-dependency. Unit tests cover allowed and forbidden edges.
  - `.github/workflows/ci.yml`, Windows x64 (D-012): fmt, check-deps, clippy `-D warnings`, `cargo test --workspace`, cargo-deny.
  - `deny.toml` (permissive licences, D-016) and the `.cargo/config.toml` alias.
  - Workspace: MSRV 1.88; serde and serde_json shared; default members are the engine crates only.
- **Drafted by** Codex CLI (read-only), then reviewed, merged and verified by Claude.
- **Also:** testkit `chunks_exact` → `as_chunks` (new clippy lint).
- **Tests:** `cargo fmt --check`, `cargo xtask check-deps`, `cargo clippy --workspace --all-targets -D warnings` and `cargo test --workspace` (all pass). `planpaint-cli` prints its version.

### 1.2 — Typed geometry in domain (2026-12-16)
- **Changed:**
  - `planpaint-domain` now holds `space.rs` (`Point`, `Affine`, and the spaces `Page`, `PdfUser`, `Raster`, `Tile`) and `geometry.rs` (`PageGeometry`, `UserRect`, `Rotation`, `RasterGrid`, `Window`), promoted from `spikes/coordinates`.
  - `pdfium_matrix` is renamed `displayed_to_tile_matrix`, so the domain names no renderer.
  - The PDF metadata reader and its edge-case tests move with the adapter in 1.3.
  - Dev-dependency on testkit; dev builds of domain and testkit use opt-level 2.
- **Tests:** `cargo test -p planpaint-domain`: 5 unit, 6 integration (testkit derivation, round trips, composition, pixel centres vs ground truth, absolute tile/matrix values, tiny UserUnit) and 2 compile-fail doctests, all pass. clippy, check-deps and deny are clean.

### 1.3 — PDFium adapter (2026-12-16)
- **Changed:** `crates/planpaint-pdf-pdfium`. Drafted by Codex CLI (read-only); reviewed, built and tested by Claude.
  - `metadata.rs`: lopdf page-geometry reader. MediaBox, CropBox and Rotate are inherited; UserUnit is not. Cycles and missing MediaBox are errors. Invalid pages get explicit per-page errors, as accepted for D-017.
  - `worker.rs`: one dedicated thread owns PDFium for the process lifetime (ADR 0004).
    - Requests go through a bounded queue, and every PDFium call runs on that thread. Native handles never leave it.
    - Initialization happens once per process.
    - `open` cross-checks lopdf and PDFium (page count, size, rotation, boxes) and fails on disagreement.
  - `worker/ffi.rs` is the only unsafe module:
    - **F01:** documents load through `FPDF_LoadCustomDocument` with a range-checked callback. The `FPDF_LoadMemDocument*` length signatures are not used, and inputs above `u32::MAX` are rejected on Windows.
    - **F06:** bitmaps are Rust-owned, 4-byte-aligned memory, created with `FPDFBitmap_CreateEx`. Returned pointer, size, stride and format are validated before rendering.
    - Rendering uses `FPDF_RenderPageBitmapWithMatrix` with `k = UserUnit · dpi / 72` over `Window`.
  - `Gray8` (0 = black) is adapter-local until `planpaint-raster` has buffers.
- **Tests:** 10 unit tests (reader, cross-check, matrix, callback bounds, bitmap layout). One native test runs with `PLANPAINT_PDFIUM_DLL` and covers all 11 fixtures: geometry, pixel probes at fixed canonical positions at 72 and 144 dpi, determinism, error paths and lifecycle. It prints SKIP and passes when the DLL is unset, as in CI. clippy, check-deps and deny are clean.
- **Review:** Codex (`docs/CODEX_1.3_REVIEW.md`, 3 High):
  1. **f32 matrix scale could misalign huge grids by about 21 px.** Fixed: renders are rejected when the worst displacement exceeds 1/32 px, with a regression test. A0 at 600 dpi stays below 0.01 px.
  2. **A second PDFium owner could destroy the library.** Fixed structurally: `xtask check-deps` now forbids `pdfium-render` in every engine crate except `planpaint-pdf-pdfium`.
  3. **Unbounded lopdf memory on hostile PDFs.** Mitigated only: a 512 MiB input limit. A decompression budget is not possible with lopdf; subprocess isolation is recorded as an open risk in ADR 0004.

### 1.4 — Project schema v1 and create/open (2026-12-16)
- **Changed:**
  - `planpaint-domain::project`: `Project`, `SourceDocument`, `Sha256`.
  - New crate `planpaint-store-fs`, the directory format per ADR 0003: `project.json`, `source/original.pdf` (managed copy, SHA-256), `history.jsonl` (empty), and `assets/`, `cache/`, `exports/`.
    - Writes are atomic (temp file, fsync, rename), and `project.json` is written last.
    - `create` refuses a non-empty directory.
    - `open` verifies the source hash and length.
    - DTOs reject unknown fields. A newer `schema_version` gives `UnsupportedVersion`, and only namespaced `extensions` are allowed.
    - `source.path` is fixed, which prevents path traversal.
  - New dependency `sha2` (MIT/Apache).
- **Deferred:** the single-writer lock and `expected_revision` checks (D-024); preserving extensions on rewrite (nothing rewrites the manifest yet); history and analysis assets (Phase 2/3); page count in the manifest (set by the import use case in 1.7).
- **Tests:**
  - store-fs: 5 tests — round trip after moving the directory; the SHA-256 "abc" vector; a non-empty directory; 10 rejection cases (tampered source, future and zero version, format, unknown fields, traversal, bad hash, bare extension key, truncated JSON); namespaced extensions.
  - domain: hex round trip.
  - clippy, check-deps and deny are clean.

### 1.4b — Raster buffers (2026-12-16)
- **Changed:**
  - `planpaint-raster`: `Gray8`, `Rgb8`, `Mask` (0/1) and `LabelMap` (u32).
    - Private fields with checked constructors; empty rasters and pixel counts above `u32::MAX` are rejected.
    - Bounds-checked `get`/`set`/`row`, plus `copy_window_from`/`paste_window` over `planpaint_domain::Window` for tile stitching. No unsafe.
  - The PDF adapter now returns the shared `Gray8`; its local type is removed.
- **Drafted by** Codex CLI (read-only) in parallel with 1.4; reviewed and verified by Claude.
- **Tests:** raster 9 unit tests (bounds, overflow, stitching tiles back into the whole image); PDF adapter 11 unit tests and 2 integration tests with PDFium. clippy and check-deps are clean.

### 1.6 — PNG export (2026-12-16)
- **Changed:** `planpaint-store-fs::export`.
  - `encode_png` writes `Gray8` or `Rgb8` as 8-bit grey or RGB. Pixels are written unchanged, with no gamma or ICC chunk (sRGB-encoded values, TR-09), and the DPI goes into `pHYs`.
  - `export_png` writes `exports/<stem>.png` atomically. The stem is restricted to `[A-Za-z0-9._-]`, may not start with a dot and is at most 100 characters, so exports cannot leave `exports/`.
- **Tests:** grey and RGB decode back to identical pixels, with 150 dpi recorded as 5906 px/m. Re-export leaves no temp file. Bad names, bad dpi and non-project directories are rejected, and a unit test covers the name rules. clippy, check-deps and deny are clean.

### 1.5 — Render profile, cache, tiled rendering (2026-12-16)
- **Changed:** drafted by Codex CLI (read-only) in parallel with 1.6; merged, built and tested by Claude.
  - **`planpaint-domain::render`:**
    - `RenderProfile` holds the dpi and a `Whole` or `Tiled { core }` layout.
    - `RenderIdentity::canonical_bytes` is a documented, versioned byte string. It covers the renderer id, source SHA-256, page, geometry, grid, layout and the fixed settings (white background, flags 0, default OCG, gray8, origin 0, halo 0). The ADR 0003 render identity is therefore explicit.
  - **`planpaint-application::render`:**
    - Ports `PageRenderer` and `RenderCache`, and the use case `render_page`.
    - A cache hit returns at once.
    - `Whole` fails with `BudgetExceeded` when the window would exceed the memory budget, so the layout and cache identity are never silently changed.
    - `Tiled` renders core-sized windows, clipped at the page edges, and stitches them.
    - Cancellation is checked between tiles (ADR 0004).
  - **Adapters:**
    - `planpaint-pdf-pdfium::PdfiumRenderer` implements `PageRenderer`.
    - `planpaint-store-fs::FsRenderCache` stores `cache/renders/<sha256>.gray8` (`PPG8` header) with exclusive atomic writes; a corrupt or short file counts as a miss and is removed.
- **Tests:**
  - application: 5 tests with a fake renderer — odd-size tiling, cache hit, budget, cancellation, identity.
  - store-fs cache: 3 tests — round trip, corrupt file, dimension mismatch.
  - PDFium: tiled equals whole on an axis-aligned fixture at 72 dpi. This control does not claim general equivalence (0.4 R4).
  - All workspace tests pass with the DLL; clippy, check-deps and deny are clean.

### 1.7 — Facade and CLI (2026-12-16)
- **Changed:**
  - New facade crate `planpaint` (ADR 0005):
    - `Engine::start(dll)` (one per process), `create_project` (the PDF is opened and cross-checked before any directory is written), `inspect` (per-page size, rotation and UserUnit, or the explicit rejection reason), `render` (through `render_page` and the project cache) and `export_png`.
    - Errors have kinds (engine, pdf, project, input, io).
    - `Worker::start_with_path` was added.
  - `apps/planpaint-cli`, binary `planpaint`:
    - Commands `create`, `inspect`, `render` and `export-png`. Import is part of `create`.
    - Options `--page` (1-based), `--dpi`, `--tile`, `--budget-mib`, `--out`, `--json` and the global `--pdfium`. There are no CLI dependencies beyond serde_json.
    - Exit codes: 0 ok, 1 error, 2 usage. With `--json`, errors print as `{"error":{"kind","message"}}`.
- **Tests:**
  - CLI end to end on the rotated, cropped, UserUnit fixture:
    - `inspect` returns the same data as `create`, with sizes matching the fixture;
    - the PNG size is `round(size · dpi / 72)`;
    - a second export is served from the cache, with identical bytes and still one cache entry;
    - a tiled export at another dpi gets a new cache entry;
    - a missing page reports 1-based numbers;
    - a non-empty directory, a tampered source and a non-PDF are rejected, and a failed import leaves no directory.
  - Usage errors are tested without the engine.
  - Manual run on the private real plan: create, inspect, then 150 dpi export in 0.8 s, served from the cache the second time.
  - clippy, check-deps and deny are clean.

### 1.8 — Testkit metrics and first golden (2026-12-16)
- **Changed:** `planpaint-testkit::metrics`, drafted by Codex CLI (read-only) in parallel with 1.7; merged and verified by Claude. It implements the `docs/QUALITY_METRICS.md` definitions that do not need the engine:
  - per-room IoU, precision, recall, spill and fragments;
  - merges evaluated over every detection (>5% of two truth rooms);
  - boundary precision, recall and F-score with an exact Euclidean tolerance;
  - composite error per pixel class (core, edge band, doorway, ink), with max error and exact counts;
  - a stable golden report (sorted keys, floats rounded to 10⁻⁶) and a comparison with per-metric tolerances.
- **Golden:** `tests/visual-regression/goldens/v1/basic-two-rooms-72.json`. It is the metric-harness baseline for an *ideal* prediction, **not** a renderer or vision baseline; those follow with the engine in Phase 2.
- **Tests:** 19 metric tests, including mandatory negative controls: a split room, merged rooms, an unmatched 6% bridge, exactly 5% not counted as a merge, a shifted boundary lowering F, erased ink and faded walls failing, and a new candidate with flat mean IoU still failing regression. The EDT is checked against brute force on every 3×3 mask, and values are hand-computed on tiny grids. testkit has 32 unit tests and 8 fixture tests. clippy is clean.

### 1.9 — Determinism and CI with PDFium (2026-12-16)
- **Changed:**
  - `apps/planpaint-cli/tests/determinism.rs`: three fixtures, including the rotated, cropped, UserUnit one, exported at 150 dpi as whole and as 256-px tiles. Two separate projects and separate processes, each with its own PDFium worker, must give byte-identical PNGs.
  - CI downloads PDFium `chromium/8179` and verifies the archive and DLL SHA-256 against the digests recorded in spike 0.4. A mismatch fails the job. The native tests therefore run in CI instead of skipping.
- **Measured:** whole vs tiled at 150 dpi differ in 455 / 3 337 / 2 892 pixels (0.02–0.08%). This is consistent with 0.4 R4 and is why the tile grid is part of the render identity.
- **Tests:** workspace with PDFium, 120 passed and 0 failed. The CI extract and digest commands were simulated locally, and both digests match. clippy and fmt are clean.

### 2.1 — Baseline segmenter in the engine (2026-12-16)
- **Changed:** new crate `planpaint-vision`, the spike 0.7 segmenter ported onto `planpaint-raster`. It changes no algorithm decisions.
  - Input is a `Gray8` intensity image, and ink means coverage (255 − intensity) ≥ threshold. A threshold of 0 is rejected.
  - Output is a `LabelMap` plus regions (id, area, bbox, border flag, kept, parent).
  - `room_labels()` maps each pixel to its top-level room, so children such as furniture count as part of that room.
  - `ALGORITHM_VERSION` = `planpaint-vision/segment/1`, for the analysis identity (2.3).
  - Dependencies: domain and raster only. check-deps passes.
- **Baseline:** `crates/planpaint/tests/vision_baseline.rs` renders three fixtures through the facade with PDFium at 150 dpi (thr 128, r 0, min 100 pt²) and scores them with the 1.8 metrics. Goldens are `tests/visual-regression/goldens/v1/vision-*-150.json`; an intended change is re-blessed with `PLANPAINT_BLESS=1`. Rooms found and mean IoU match spike 0.7. The fragment counts are **not** comparable: the 1.8 metric counts every distinct intersecting candidate minus one (BATH 58), while the spike counted overlaps above 1% (BATH 30). Matching also changed from largest overlap to highest IoU (Codex 2A review):

  | Fixture | Rooms found | Mean IoU | Merged | Fragments | Boundary F |
  |---|---:|---:|---:|---:|---:|
  | basic-two-rooms | 1 | 0.50 | 2 | 0 | 0.93 |
  | apartment | 63 | 0.78 | 2 | 62 | 0.40 |
  | apartment-combined | 63 | 0.78 | 2 | 62 | 0.40 |

  Known failures are asserted explicitly: the plain wall gap merges two rooms, hatching shatters a room into ≥10 fragments, and at least 3 rooms are clean (IoU ≥ 0.95).
- **Negative control:** a tampered golden (`detected_rooms` 63 → 64) fails the test.
- **Tests:** workspace with PDFium, 125 passed. fmt, clippy, check-deps and deny are clean.

### 2.2 — Preprocessing profile and light-ink fixtures (2026-12-16)
- **Changed:**
  - `planpaint_vision::Profile` is set in page units, independent of dpi. It holds the threshold, the closing radius in 1/100 pt and the minimum area in pt². `params(dpi)` converts it to pixel parameters, rounding the radius to the nearest pixel and truncating the area, as in spike 0.7. `canonical()` gives the stable identity text.
  - Profile `DEFAULT` = thr 32, r 0, min 100 pt².
  - Testkit `Pen`, `PageSetup::wall_pens` and `line_pen` were drafted by Codex (read-only) and verified by Claude.
  - New fixtures:
    - `apartment-grey-hairlines`: 0.1 pt walls in RGB 0.55, unfilled;
    - `apartment-coloured-pens`: 0.1 pt walls cycling light red, yellow, cyan and green.
  - Both have truth identical to `apartment`.
  - The PDFium test checks the hollow wall interior and the outline edges for outlined fixtures.
- **Unchanged:** all 44 previously generated fixture files (PDF, truth and PNG at 72 dpi) are byte-identical. They were checked by generating them before and after the change.
- **Measured** at 150 dpi, min 100 pt² (fixtures only):

  | Fixture | thr 128 | thr 64 | thr 32 |
  |---|---:|---:|---:|
  | apartment (black) | 0.783 | 0.781 | 0.780 |
  | grey hairlines | **0.072** | 0.818 | 0.777 |
  | coloured pens | **0.072** | 0.496 (4 merged) | 0.777 |

  Values are mean IoU. Threshold 128 reproduces the 1.10 real-plan failure, and 32 restores the black-ink level.
- **New known failure:** outlined walls are hollow, so at thr 32 their interiors become 14 extra enclosed "rooms" (77 vs 63), with about 150 k px of spill onto wall pixels. Detecting walls drawn as pairs of lines belongs to 2.7/2.8 (vector evidence and confidence).
- **Goldens:** `vision-apartment-grey-hairlines-150.json` and `vision-apartment-coloured-pens-150.json`, both with the default profile. The test asserts three things: thr 128 has mean IoU < 0.2 on both light-ink fixtures (negative control); the default profile is within 0.02 of black; and the hollow-wall failure is present.
- **Tests:** workspace with PDFium, 131 passed. fmt, clippy, check-deps and deny are clean.

### 2A review fixes (2026-12-16)
- **Codex review** (read-only, Critical/High only): `docs/CODEX_2A_REVIEW.md`, two High findings, both fixed.
  - **`Profile::params` used f64 and flipped exact boundaries.** 0.36 pt at 100 dpi gave 0.49999… px, so a radius of 0 instead of 1. 1296 pt² at 110 dpi gave 3024 instead of 3025 px². Now:
    - the conversion is exact integer arithmetic: the radius rounds half up, the area truncates;
    - analysis requires a whole-number dpi in 1..=10 000, and fractional dpi is rejected;
    - both boundaries are regression tests (the old formula fails them), and every value 0..2000 at 8 dpis is checked against exact rational arithmetic.
  - **The 2.1 log claimed exact reproduction of spike 0.7.** Fragment counts use a different definition, and matching changed. The entry is corrected.
- Baseline goldens are unchanged (all profiles in them use r 0 at 150 dpi).

### 2.3 — Domain region model and analysis identity (2026-12-16)
- **Changed:** `planpaint_domain::analysis`.
  - **`Region`** (id, area, bbox, touches_border, kept, parent).
  - **`Regions`**, a validated list for a canvas, built with `Regions::new`. It rejects ids that are not dense and 1-based, a parent that is missing, the region itself or 0, parent cycles, a bbox that is empty, inverted or off the canvas, a zero-area region with a non-zero bbox, and an area larger than its bbox. It provides `root`, `rooms`, `get`, `len` and `is_empty`.
  - **`AnalysisIdentity`**: render identity + algorithm + parameters, with canonical bytes v1 (`planpaint/analysis/1\0`, every field length-prefixed, barrier count 0 until 2.5).
  - **`RegionRef`** `(analysis_revision, region)`, per ADR 0003.
- `planpaint-vision` now returns the domain `Regions`; its own copy is removed. Segmentation output passes the same validation as stored data.
- **Tests:** a valid hierarchy with roots and rooms; each invalid record as a negative case (10 cases); identity bytes differ when any field changes, including a character moved between length-prefixed fields. The vision baseline goldens are unchanged. clippy is clean.

### 2.4 — Immutable analysis revisions in the project (2026-12-16)
- **Changed:** `planpaint-store-fs` gains `save_analysis`, `load_analysis` and `list_analyses`.
  - **Records:** `analyses/<n>.json` holds the identity SHA-256, page, algorithm, parameters, size, region count and asset digests.
  - **Label map:** `assets/<sha>.png`, RGBA 8-bit, one u32 label per pixel (LE), lossless. This decides the ADR 0003 open question for v1.
  - **Regions:** `assets/<sha>.json`, `planpaint-regions` v1.
  - **Unchanged:** `project.json` stays schema v1.
- **Guarantees:**
  - Assets are named by their SHA-256 and re-verified on load.
  - A record is published by a no-clobber hard link, so a revision is never overwritten or reused.
  - Saving an existing identity returns its revision and writes nothing.
  - The label map is checked for consistency on save and on load: every label has a kept region, and each kept region's pixel count and bbox match its record exactly.
  - The PNG decoder is limited to the recorded size, and anything other than RGBA8 of that size is rejected.
  - Records use `deny_unknown_fields`; a newer schema gives `UnsupportedVersion`.
  - Only canonical names (`1.json`, not `01.json` or `0.json`) count as revisions.
- **Tests (6):**
  - round trip;
  - deduplication with no file rewritten;
  - a second revision reusing the assets;
  - inconsistent inputs rejected before anything is written;
  - a flipped asset byte (png and json) reported as corrupt;
  - record edits (count, width, revision, unknown field);
  - a newer version;
  - a correctly addressed PNG of the wrong size;
  - valid but mismatched assets;
  - non-canonical record names.
- **Negative control:** with the load consistency check removed, the mismatched-assets test fails.
- **Deferred:** the single-writer lock (D-024). Two concurrent saves of the same identity can still create two revisions, though never a corrupt or overwritten one. Facade and CLI wiring belongs to 2.10.
- **Tests:** workspace with PDFium, 140 passed. fmt, clippy, check-deps and deny are clean.

### 2B review fixes (2026-12-16)
- **Codex review** (read-only, Critical/High only): `docs/CODEX_2B_REVIEW.md`, six High findings, all fixed.
  1. **Unbounded memory.** Every file is size-checked before it is read:
     - record 16 MiB, regions 256 MiB;
     - label PNG ≤ raw size + overhead;
     - counter 32 B.
     A canvas may have at most 200 M pixels (`MAX_ANALYSIS_PIXELS`). Large buffers are reserved fallibly.
  2. **Quadratic cycle check.** Parent eligibility now requires the child's box inside the parent's with a strictly smaller box area. Box area therefore decreases along every chain, so cycles are impossible and validation is O(n). A 200 000-link chain validates instantly.
  3. **Unverified identity.**
     - The record (schema **v2**; v1 was only ever written by tests and is rejected) stores the identity **canonical bytes**.
     - Page, source, canvas, algorithm, parameters and barrier geometry are parsed back from those bytes by the new `RenderFacts::parse` and `AnalysisFacts::parse`. Both are strict: exact length, canonical barrier order, and allocation bounded by the input.
     - `save_analysis` takes no page argument (it comes from the identity) and rejects identities of another source PDF.
     - Barrier provenance must describe exactly the identity's geometry.
  4. **Dedupe accepted corrupt revisions.** A matching revision is now fully loaded and must hold the same label map and regions. Otherwise the result is an error: corrupt, or "same identity but different results".
  5. **Border and parent flags were trusted.** `Regions::new` derives `touches_border` from the bbox and rejects a mismatch (`BadBorder`). Parents must be kept, off the border, and enclose the child's box. The vision baseline output passes the stricter rules.
  6. **Revision reuse.** A durable `analyses/counter` is written before each publish, and the next number is max(counter, highest) + 1 with checked arithmetic. A deleted highest record no longer frees its number, and a malformed counter is an error.
- **Tests:**
  - domain: 16 tests;
  - store: 12 tests, including a foreign source, page from the identity, a re-pointed identity (wider or huge canvas), an oversized record, dedupe of corrupt or conflicting revisions, number reuse after deletion, counter overflow and a malformed counter, and barrier provenance round trip and tampering.
- **Mutation check:** ignoring the counter, skipping the source check and skipping dedupe verification are each caught by a failing test.
- **Tests:** workspace with PDFium, 151 passed. fmt, clippy, check-deps and deny are clean.

### 2.5 — Barriers (2026-12-16)
- **Domain** (commit 04ce08a):
  - `Barrier` is a segment in canonical page space with a `BarrierSource` (user or agent). Coordinates are finite and within ±10⁷ pt.
  - Analysis identity is now v2 and carries the barrier geometry. The geometry is direction-independent, sorted and deduplicated with -0 canonicalized. Provenance is recorded but not hashed.
- **Storage** (2B fixes): barriers and their provenance are stored in the record and must match the identity's geometry.
- **Vision:** `apply_barriers(image, grid, barriers)` draws each barrier as black ink before segmentation, so labelling and regrowth never cross it at any threshold or radius.
  - Segments are mapped with `RasterGrid::page_to_raster` and clipped to the canvas (Liang–Barsky, ±1 px), so the work is bounded by the canvas size.
  - The cells between the endpoints are drawn as a 4-connected chain. Labelling is 4-connected, so an 8-connected line would also block it. The 4-connected chain is kept as a margin, and the doc says so.
  - A size mismatch gives `GridMismatch`.
- **Measured** (PDFium, 150 dpi, default profile): on `basic-two-rooms`, one user barrier across the opening takes the rooms from merged (mean IoU 0.50) to 2 rooms, 0 merged, min IoU 0.998.
- **Negative controls:**
  - without a barrier, or with a barrier that stops short (fixture and unit test), the rooms stay merged;
  - an 8-connected Bresenham mutation is caught by the cell-count test, and the gap tests still pass, as the analysis above explains.
- **Tests:**
  - unit: vertical, steep reversed and shallow diagonal barriers at r 0 and r 2; clipping of a ±10⁷ pt segment; entirely outside; exact 4-connected cell count; grid mismatch;
  - facade: `crates/planpaint/tests/barriers.rs`.
  - Workspace with PDFium: 154 passed. fmt, clippy, check-deps and deny are clean.

### 2.6 — Merge and split of cells (2026-12-16)
- **Changed:**
  - `planpaint_raster::CropMask`: a binary mask placed on the canvas (the ADR 0003 bounding-box crop), never empty, with overflow-checked placement.
  - `planpaint_domain::Derivation`:
    - `Merge { cells }`, ids ascending;
    - `Split { cell, barrier, part, parts }`.
  - `planpaint_vision::edit`, where both operations return `DerivedRegion`s and never change the analysis. A cell is a region together with its descendants.
    - **`merge_cells`** builds the union. It rejects fewer than two cells, unknown, dropped, border, duplicate or nested cells, and size mismatches.
    - **`split_cell`** cuts along a barrier using exactly the pixels a barrier draws (`barrier_cells`, now shared with `apply_barriers`). It labels 4-connected parts, then gives the cut pixels back by BFS from raster-order seeds, so the parts partition the cell exactly. Fewer than two parts gives `NotSplit`.
  - Ink between merged cells is not added; what is painted under ink is decided by the effective paint area (ADR 0002, Phase 3).
- **Measured** (PDFium, apartment, 150 dpi, default profile): the hatched room shatters into 58 fragments, and its best single cell has IoU 0.111. Merging the 59 cells lying mostly inside it raises IoU to **0.910**. The rest is hatch-line ink.
- **Tests:**
  - **Unit:** the merge equals cells plus children exactly; every invalid selection is rejected; three cuts (vertical, diagonal, through a child) each partition the cell exactly, with no gap or overlap; a cut that misses or stops short gives `NotSplit`; border and size checks.
  - **Raster:** CropMask placement and overflow.
  - **Facade:** `crates/planpaint/tests/edits.rs` asserts the gain is > 0.4 and that the merge contains only pixels of the chosen cells.
  - Workspace with PDFium: 160 passed. fmt, clippy, check-deps and deny are clean.
- **Deferred:** recording derivations in the operation log (history lands with painting in Phase 3).

### 2C review fixes (2026-12-16)
Codex reported 8 High findings for stage 2C, none Critical (`docs/CODEX_2C_REVIEW.md`). All are fixed.
1. **Barrier direction:** pixels drawn depended on direction, and clipping lost an exact endpoint. Fixed with `Barrier::canonical_endpoints`, used by `barrier_cells`; unclipped endpoints are returned exactly. Tested in both directions and on the `-0.01 -> 2.0` end cell.
2. **Split with ink-outlined children:** a short cut "split" a room whose child was ringed by ink. Split now works on the cell's filled area (`Exterior`), and parts are the components that hold cell pixels. Tested with an ink ring: a short cut gives `NotSplit`; a full cut keeps the child on its side; ink never appears in the output.
3. **Cost:** membership is now one O(n log n) pass (ancestors first, by box area). Masks are built in one pass plus one pass per part's own box. Tested on a 50 000-deep chain.
4. **Float round trip:** `serde_json` `float_roundtrip` is enabled in store-fs. Tested with `7.4399999999999995` and `0.1 + 0.2`; disabling the feature fails the test.
5. **Identity integrity:** the record now stores `identity_sha256`, which is checked on load, and load refuses an analysis whose source is not the project's PDF. Tested with a copy into another project, plus a negative control.
6. **Render facts:** `RenderFacts::parse` rejects non-positive or non-finite dpi and zero width or height. `check_size` rejects empty canvases. PNG reads have an absolute ceiling, `MAX_PNG_BYTES`.
7. **Parent links:** a parent must really enclose its child. The same `planpaint_raster::Exterior` flood is now used by containment, by save/load verification and by split. Tested with an open U shape; disabling the check fails the test; the vision goldens are unchanged.
8. **Save/load budgets:** save enforces the load limits (PNG and regions JSON) before publishing, so a saved revision always loads. This is not unit-tested, because it needs more than 256 MiB of input.
- Workspace with PDFium: 167 passed. fmt, clippy, check-deps and deny are clean.

### 2.7 — Vector and text evidence, D-013 path-coordinate check (2026-12-16)
- **Changed:**
  - `planpaint_domain::evidence`:
    - `PageEvidence` holds paths and chars.
    - `VectorPath` holds per-subpath polylines, stroke (RGBA and width in canonical pt), fill, and `clipped`/`curved` flags.
    - `TextChar` holds the character, origin, box and the `generated` flag.
    - `words()` groups characters on real or generated whitespace.
    - `flatten_cubic` flattens Béziers at a 0.5 pt step, between 1 and 64 pieces.
    - Everything is in canonical page space (ADR 0001).
  - `planpaint-pdf-pdfium`:
    - `Worker::evidence(doc, page)` walks the page objects and descends into form XObjects.
    - Object matrices are composed with the parent's: object → form → page user → canonical.
    - Stroke width is scaled by the transform. Text comes from PDFium's text layer.
    - Budgets: 10 M points, 1 M characters, form depth 32. They fail with `EvidenceTooLarge`; malformed data fails with `EvidenceFailed`.
  - Facade: `Engine::evidence(dir, page)`.
- **D-013 path-coordinate verification**, `crates/planpaint-pdf-pdfium/tests/evidence.rs`:
  - **All 12 catalog fixtures** (rotations, CropBox offset, UserUnit 2, combined, pens, optional content):
    - every wall and furniture polygon is found vertex for vertex within 0.01 pt;
    - pen colours are within 1/255 and pen widths within 0.001 pt;
    - hatches are flagged `clipped`, and only door swings are `curved`;
    - every text item is found at its baseline origin.
    - Negative control: a polygon moved by 1 pt is not found.
  - **Render alignment at 150 dpi:** sampled outlines land on ink at a rate of 1.0000 in every fixture. Shifted by (17.3, 23.9) pt, the rate is 0.024–0.066.
  - **Nested form XObjects** (`/Matrix` and `cm` at two levels, one a quarter turn): coordinates and width 2 pt match the hand-computed values. Dropping the parent matrix (mutation) fails the test.
- **Measured on the private real plans** (`crates/planpaint/tests/evidence_real.rs`, gated by `PLANPAINT_REAL_PDF`, aggregates only):

  | Plan | Paths | Filled | Clipped | Curved | Points | Chars / words | Ink on outlines | Shifted |
  |---|---|---|---|---|---|---|---|---|
  | Roof terrace | 9 541 | 158 | 10 | 449 | 34 243 | 175 / 24 | 0.9954 (132 506 samples) | 0.2021 |
  | Section | 11 118 | 355 | 0 | 488 | 43 003 | 190 / 26 | 0.9897 (570 576 samples) | 0.1573 |

  The remaining 0.5–1% is not yet explained. Hypotheses: near-white strokes (the ink test is < 250), hidden optional content, or clipping by an ancestor form.
- **Known limitations:**
  - Evidence lists objects regardless of optional-content visibility. The test confirms that hidden furniture is still extracted.
  - Clipped objects keep their unclipped geometry; only the flag is set.
  - Text-object glyph outlines and images are not path evidence.
- **Tests:**
  - Domain: words and flattening.
  - FFI: subpath building, including close-then-continue and malformed curves.
  - Native: the verification above.
  - Workspace with PDFium: 172 passed. fmt, clippy, check-deps and deny are clean.

### 2.7 review fixes (2026-12-16)
Codex reported 4 High findings for 2.7, none Critical (`docs/CODEX_2.7_REVIEW.md`).
1. **Point budget after allocation:** fixed.
   - Raw path segments are now charged before they are read (`MAX_EVIDENCE_SEGMENTS`, 4 M).
   - Points are charged while polylines are built, including each flattened curve. `build_subpaths` takes the remaining budget.
   - Tested: 1 000 long curves need 64 001 points, and fail at a budget of 64 000.
2. **Shading objects aborted the page:** fixed. Matrices are requested only for path and form objects. A native test with `sh` followed by a line passes; requesting the shading's matrix again (mutation) fails it.
3. **Quadratic text-page build:** fixed. Text objects, including those inside forms, are counted during the walk, and more than `MAX_TEXT_OBJECTS` (10 000) is refused before PDFium builds its text page. Tested at 10 001 (refused) and 10 000 (all characters read).
4. **Form expansion during page loading:** partly addressed. A cumulative object budget now applies (`MAX_EVIDENCE_OBJECTS`, 1 M). The expansion itself happens inside `FPDF_LoadPage`, which rendering also calls, so it remains the open ADR 0004 question: parsing untrusted PDFs in a memory- and time-limited subprocess.
- Workspace with PDFium: 178 passed. The real-plan alignment numbers are unchanged.

### 2.8 — Confidence features, uncertainty states, gap proposals (2026-12-16)
- **Changed:** `planpaint_vision::confidence` (`CONFIDENCE_VERSION` "planpaint-vision/confidence/1"). `ConfidenceProfile` thresholds are in 1/100 pt; the default `thin800cpt-gap4800cpt` means an inscribed radius of 8 pt and an opening of up to 48 pt.
  - **Features** (`RegionFeatures`), for each kept region off the border, measured on its filled area (the region plus everything it encloses):
    - `area_pt2` (with descendants), `bbox_fill`, `inscribed_pt` (exact EDT), `descendants`;
    - `words`: evidence words whose box centre lies in the innermost enclosing region;
    - `proposals`.
  - **States:**
    - `Fragment` if the inscribed radius is below the thin limit;
    - otherwise `Merged` if the region holds a verified gap proposal;
    - otherwise `Candidate`.
    - **No numeric confidence score** (TR-29): it needs calibration against labelled plans (2.11).
  - **Gap proposals** (`GapProposal`), conservative and never applied automatically. `approve(source)` turns one into a `Barrier`.
    1. Cores are the pixels farther than half the gap limit from the boundary, with at least r² pixels each.
    2. Pixels are assigned to cores by breadth-first search.
    3. Each touching pair gives a cut along the principal axis of its seam, extended by 2 px. The cut must be no longer than one opening (2r + 4 px).
    4. The cut is verified only if removing its barrier pixels really separates the two cores.
    - Border regions are analysed without filling; their proposals are marked `open`.
- **Tests:**
  - **Unit, vision (10):**
    - a door is proposed, verified, and separates the rooms once approved;
    - a chain of three rooms gets one proposal per door;
    - negative controls: closed rooms, wide L shapes, openings wider than the limit (including two doors around a free-standing post, which is filled like furniture), and a room too small to have a core is not cut in half;
    - several collinear necks are rejected by length;
    - a triangle of cores yields no proposal because nothing separates;
    - fragments and word placement; grid mismatch.
    - Mutations disabling the separation check, the length rule or the core-size rule each fail a test.
  - **Facade with PDFium** (`crates/planpaint/tests/confidence.rs`):
    - `basic-two-rooms`: one region, `Merged`, holding the words LEFT and RIGHT. One proposal at x 350.2, y 209.5–250.8, in the opening (x 345–355, y 210–250). Once approved: 0 merged rooms, min IoU 0.998.
    - `apartment` and its grey and coloured hairline variants: 58 of the 59 BATH hatch cells and all 14 hollow-wall interiors (the 2.2 known failure) are `Fragment`; every room name lies in exactly one non-fragment region; no proposals, because the door swings close the doors.
- **Measured on the private real plans** (`evidence_real.rs`, aggregates only, no truth yet):

  | Plan | Regions | Candidate | Fragment | Merged | Proposals | Words placed |
  |---|---|---|---|---|---|---|
  | Roof terrace | 155 | 33 | 121 | 1 | 1 | 13/24 |
  | Section | 1 185 | 428 | 754 | 3 | 6 | 0/26 |

  Whether these states and proposals are right is unknown until 2.11 provides labelled truth. On the section, the text lies outside regions or on ink. A release run of the section (render, segmentation, evidence and assessment) takes 3.4 s.
- **Known limitations:**
  - Rooms joined in a cycle (a hole inside the merged region) are filled into one region, so they get no proposal.
  - Rooms too small to have a core are never separated.
  - Cost grows with the sum of region bounding-box areas.
- Workspace with PDFium: 184 passed. fmt, clippy, check-deps and deny are clean.

### 2D review fixes (2026-12-16)
Codex reported 5 High findings for stage 2D, none Critical (`docs/CODEX_2D_REVIEW.md`).
1. **Native resource exhaustion** (form expansion and huge text objects inside PDFium): **not fixable in process.** Recorded as an open risk in ADR 0004: page loading, rendering and text extraction for untrusted PDFs need a memory- and time-limited subprocess before public beta.
2. **Float rounding at thresholds:** fixed. Gap and thin thresholds are now exact `u128` fractions (`Thresholds`), and `assess` requires a whole-number dpi, like `Profile`. At 100 dpi a 46.08 pt limit is exactly a 32 px radius. A scene with a 64 px opening now gets its proposal. Restoring the old f64 formula (mutation) fails the test.
3. **Quadratic verification:** fixed. Core representatives are recorded while components are extracted, so `first_core` is O(1). Every verification flood is charged to the work budget.
4. **No cumulative work limit:** fixed.
   - A work budget, the larger of 64 M pixels and 16 × the canvas, covers windows and verification floods. Exceeding it gives `VisionError::WorkBudget`; tested.
   - Descendant counts and areas are aggregated bottom-up in one sorted pass. Tested on a 50 000-deep chain.
   - Word centres are sorted by (y, x) and found per window row by binary search.
5. **Memory and overflow:** fixed.
   - Windows are capped at `MAX_WINDOW_PIXELS` (16 M, about 30 B per pixel). Border regions larger than that are skipped, because they have no features; other regions fail with `WorkBudget`.
   - Window expansion saturates; tested at `u32::MAX`.
- Fixture and real-plan measurements are unchanged. The section's release run dropped from 3.4 s to 2.1 s.
- Workspace with PDFium: 187 passed. fmt, clippy, check-deps and deny are clean.

### 2.9 Region previews and annotated overview (2026-12-16)
- `planpaint-vision::preview` (`PREVIEW_VERSION` "planpaint-vision/preview/1").
- `overview`:
  - Each cell (a kept non-border region with its descendants) is tinted from a 12-colour palette that is multiplied with the ink.
  - Fragments are light grey and gap proposals are red lines.
  - Every non-fragment cell is labelled with its id in a built-in 3 × 5 digit font. The label is placed at the region's new `anchor`, a point that lies inside the region even for L and U shapes.
  - Overlapping labels are moved down or up by one label height.
  - The image is box-filtered to at most `OVERVIEW_MAX_SIDE` (1600 px) using integer arithmetic only, so output is deterministic.
- `region_preview`: one cell cropped to its bbox plus a margin, highlighted against grey context, at most `REGION_MAX_SIDE` (512 px). An unknown or empty id returns `VisionError::UnknownRegion`.
- Tests: 5 unit tests on exact pixels.
  - Tint, fragment, ink and background colours.
  - The proposal crossing the door.
  - Label box and digit glyphs.
  - Size cap and grid mismatch.
  - Label collision. A mutation that disables collision avoidance fails this test.
- The L-shape test asserts that the anchor lies inside the L.
- Fixture and real-plan overviews are written via `export_png`, and copied out when `PLANPAINT_PREVIEW_OUT` is set. They were checked visually: apartment rooms are tinted and numbered, BATH hatch is grey, and the basic-two-rooms proposal crosses the opening. The roof-terrace overview is legible at 1600 px.
- Workspace with PDFium: 192 passed. fmt, clippy, check-deps and deny are clean.

### 2.10 CLI `analyze` and `regions` (2026-12-16)
- **Facade:** `Engine::analyze`, `Engine::regions` and `Engine::region_preview`. The facade now depends on `planpaint-vision`, which ADR 0005 allows.
- **`analyze`:**
  - Renders the page (whole layout, cached) at a whole-number dpi, draws the given barriers, segments and stores the analysis.
  - An identical analysis keeps its revision.
  - Assesses the regions with the page's words and writes `exports/analysis-<rev>-overview.png`.
- **`regions`:** loads a stored analysis (the latest by default) and assesses it again. Its report equals the `analyze` report apart from the overview path; tested on fixtures and both real plans.
- **Report** (`AnalysisReport`):
  - Header: revision, page, dpi, canvas, algorithm, parameters, assessment version and profile, barriers.
  - Per region: state, parent, area, bbox and anchor in page points, inscribed radius, bbox fill, descendants, words, proposal count.
  - Per proposal: a `barrier` line, width, the two side areas, `open`.
  - Coordinates are rounded to 0.01 pt.
- **Approving a proposal:** copy its `barrier` into `analyze --barrier X0,Y0,X1,Y1`, which is repeatable. The text output prints each proposal in that form.
- **CLI:**
  - `analyze <dir> [--page] [--dpi] [--barrier]... [--budget-mib]`.
  - `regions <dir> [--revision] [--preview ID] [--budget-mib]`.
  - Every command takes `--json`. Usage errors exit with 2, other errors with 1.
  - `--preview` writes `exports/analysis-<rev>-region-<id>.png`.
  - `AnalysisSummary` and `StoredAnalysis` now expose `dpi`.
- **Tests** (`apps/planpaint-cli/tests/analyze.rs`), on basic-two-rooms:
  - Usage errors.
  - `regions` before any analysis is an input error.
  - The first analysis gives one merged region holding LEFT and RIGHT, plus one proposal in the opening.
  - Re-running keeps the revision.
  - Approving the proposal gives revision 2 with two candidates, one word each, and no proposals.
  - `regions` equals `analyze` for both revisions.
  - Region preview works; an unknown id or revision is an error.
  - A mutation that ignores barriers fails the test.
- **Real plans (release):**
  - Roof terrace: 0.64 s for analyze, 0.48 s for regions, 31 KB of JSON.
  - Section: 2.63 s for analyze, 1.35 s for regions, 247 KB of JSON.
  - States and proposals are unchanged from 2.8.
  - The section's JSON is large for an agent context. The MCP slice (2.12) should page or filter it, for example by omitting fragments.
- Workspace with PDFium: 194 passed. fmt, clippy, check-deps and deny are clean.

### 2.12 Thin MCP slice (2026-12-16)
- **ADR and binary:** ADR 0006 / D-027 (Proposed) records the filesystem scope and transport. `apps/planpaint-mcp` adds the `planpaint-mcp --root <dir> [--pdfium <dll>]` binary, which depends only on the facade.
- **Protocol:**
  - Synchronous newline-delimited JSON-RPC 2.0 over stdio, with no tokio and no `rmcp`.
  - Methods: `initialize` (protocol 2025-06-18, 2025-03-26 or 2024-11-05; the newest is chosen for unknown versions), `ping`, `tools/list` and `tools/call`. Notifications get no reply.
  - Malformed JSON gives -32700; batches and request lines over 1 MiB give -32600 (an over-long line is skipped); unknown methods give -32601; unknown tools give -32602.
  - Tool failures are results with `isError` and `{kind, message}`.
- **Tools** (contract `planpaint.v1`, pages 1-based):
  - `list_projects`.
  - `inspect_project`.
  - `analyze_page`: dpi up to 600 and at most 1000 barriers, recorded with source `agent`. Returns counts, proposals and the overview path.
  - `list_regions`: fragments omitted by default; offset and limit (default 100, maximum 500); `next_offset` for the next page.
  - `get_overview`: regenerates the overview for any revision and returns a PNG image.
  - `get_region_preview`.
  - Arguments are checked strictly: unknown keys and out-of-range values are input errors.
- **Scope:**
  - Projects are plain names directly under the canonical root. The canonical project path must have the root as its parent, which also refuses junctions and symlinks.
  - Results report project-relative paths only.
  - PDFium starts on the first tool that needs it.
- **Facade:** adds `open_project` (manifest only, no PDFium) and `Engine::overview`.
- **CLI fix:** the CLI's `analyze`/`regions` JSON now reports `page` 1-based, as on the command line. It was 0-based in 2.10.
- **Tests:**
  - Unit: base64 against the RFC 4648 vectors; name rules; skipping over-long lines.
  - Protocol and scope over stdio, without PDFium: initialize, ping, tools/list, the error codes, the notification, and strict arguments. A junction escape is refused; a mutation that removes the parent check fails this test.
  - With PDFium:
    - list, inspect, then `list_regions` before any analysis (an error).
    - Analyse: one merged region with LEFT and RIGHT and one proposal. The overview comes back as a PNG.
    - Approve the proposal: revision 2 with two candidates.
    - Paging and the state filter; region preview and an unknown region.
    - The barrier is recorded with `agent` provenance.
- **Real plans (release), projects from 2.10:**
  - Roof terrace: `list_regions` returns 34 regions (16 KB); the overview is 130 KB.
  - Section: `list_regions` returns 100 of 431 regions with `next_offset` 100 (45 KB); 6 proposals; the overview is 131 KB.
- Workspace with PDFium: 199 passed. fmt, clippy, check-deps and deny are clean.

### 2E review fixes (2026-12-17)
Codex reported 8 High findings for stage 2E, none Critical (`docs/CODEX_2E_REVIEW.md`). A Codex fix check rated 6 fixed and 2 partial, and found one new High issue (item 9), which is fixed.
1. **Filesystem escape through links:** partly fixed. Before a tool uses a project, the MCP server walks its tree and refuses any symlink, junction or reparse point (`store_fs::check_no_links`, at most 100 000 entries). Root-level aliases are refused too. Tested with an `exports/` junction out of the root. **Limitation:** the check runs at open time; a link swapped in while a tool runs is not caught. Root-confined no-follow file operations remain a backlog item, before public beta.
2. **Segmentation memory:** partly fixed. Segmentation fails with `WorkBudget` above `MAX_REGIONS` (1 000 000) components, before region tables are built. **Limitation:** the two full-canvas `u32` buffers (about 1.6 GB at the 200 M-pixel limit) are allocated first; a lower canvas cap or a memory budget is a backlog item.
3. **Quadratic containment and label placement:** fixed. Containment finds candidates through a row index of bbox corners, under a work budget (at least `MIN_CONTAINMENT_WORK`, 16 × the canvas). Label placement uses an occupancy bitmap and tries at most `MAX_LABELS` labels. Tested with about 800 000 one-pixel regions and a tiny budget.
4. **Unbounded listing:** fixed. `store_fs::read_manifest` reads at most 1 MiB and does not touch the source; `open` checks the source size against the manifest (and `MAX_SOURCE_BYTES`) before reading. Tested: longer source, oversized claim, huge manifest, and manifest-only reads.
5. **Unusable revisions:** fixed. `Engine::analyze` assesses and draws the overview before storing the revision. Not unit-tested (it needs a room above 16 M pixels).
6. **MCP overwrote exports:** fixed. The engine returns previews as `Preview` values (`png()`, `export()`). MCP encodes them in memory and writes nothing to `exports/`; `analyze_page` no longer reports an overview path. The CLI still writes `exports/analysis-<rev>-overview.png` and `-region-<id>.png`, as documented. Tested: a user file with that name survives an MCP session.
7. **Barrier reports:** fixed. `analyze` and `regions` both report canonical geometry (direction-independent, sorted, deduplicated) at full precision. Tested: the barrier reversed and given twice gives the same revision and the same report.
8. **Batch-mandatory protocol version:** fixed. `2025-03-26` is no longer negotiated; tested.
9. **New (fix check): aggregate tree scans in `list_projects`:** fixed. Listing does not scan project trees; it reads only manifests that are not links. Aliases are refused, so one tree cannot be scanned many times. Tested; removing the alias check fails the test.
- ADR 0006 updated: link-free projects, negotiated versions, in-memory previews, storing only after a complete analysis.
- Workspace with PDFium: 202 passed. fmt and clippy are clean.

### 2.11 — Real-plan labelled truth (2026-12-17)
- **Changed:**
  - The maintainer labelled the roof-terrace plan (`ezgi-cati.pdf`) on the numbered overview: bathroom = 18 + 73, the stair treads belong to stair 31, door swings are floor, and the proposed barrier in 17 is wrong (no wall there). Unmarked candidates are taken as the algorithm found them.
  - `testpdfs/ezgi-cati.rooms.json` (private, git-ignored) names 16 rooms as region ids of that analysis, with anchors that check the ids, an optional page-point box (the stair) and ignored regions (401, 615: unclear).
  - `crates/planpaint/tests/real_plan.rs`: with `PLANPAINT_TRUTH=1` it freezes the spec into a 16-bit truth map (`testpdfs/ezgi-cati.truth-150dpi.png`, with a preview). Later runs measure the current segmenter against that frozen map, so the truth no longer depends on region ids. Metrics are compared with a private golden (`PLANPAINT_BLESS=1` to re-bless). Without PDFium or the private files the test prints SKIP.
  - `planpaint_testkit::raster::LabelMap::from_png16`.
- **Result (150 dpi, default profile):** 16 rooms, none missing, none merged; mean IoU 0.93, minimum 0.44.
  - Clean (IoU 1.0): terrace with all furniture, 11 other rooms.
  - Known failures, asserted by the test: the stair is shattered by its treads (32 fragments, IoU 0.44); door swings split rooms (bathroom 0.85, room 171 0.74, interior 17 0.98 with 2 fragments); a fixture splits room 397 (0.89).
  - Assessment: region 17 is marked `merged` and gets one gap proposal, which is a false positive (no wall there). Not yet measured by the test.
- **Limits:** ink pixels and unassigned regions are ignored, so this truth measures merges, fragments and missing rooms, not spill or boundary accuracy; and it starts from the algorithm's own regions, so it can under-report errors the maintainer did not mark.
- **Tests:** PNG16 round trip; real-plan test with PDFium. Workspace with PDFium: 204 passed. fmt, clippy and check-deps are clean.
- **Follow-ups (Phase 3 or a later vision task):** door-swing arcs and stair treads should not split rooms; proposals need a check against real plans.

### 3.1 — Operation log, undo/redo, lock (2026-12-17)
- **Changed:**
  - `planpaint_domain::history`: `OpId`, `Actor`, `Rgb`, `Opacity`, `ChildPolicy`, `OperationKind` (first type: `PaintSolid`), `Operation` and `History` (validation, active ancestry, undo and redo targets).
  - `planpaint_store_fs` (`history.rs`): `append`, `undo`, `redo`, `load_history`, `ProjectLock`; new errors `InvalidHistory`, `Locked`, `Conflict`, `NothingToUndo`, `NothingToRedo`. The manifest keeps `extensions` when rewritten.
  - Format documented in `FILE_FORMATS.md` §6.
- **Tests:** domain (ids, colours, opacity, undo/redo with branches, structure checks); store (append/undo/redo/branch round trip, lock, revision conflicts, torn last line, eight malformed logs, invalid operations not written). Workspace with PDFium: 213 passed. fmt, clippy and check-deps are clean.
- **Known limitations:**
  - A crash after the record is synced but before the manifest is published leaves an inactive record that a later redo from its parent can reach.
  - Analysis saves do not take `project.lock` yet; they keep their own revision counter.
  - Painting is recorded but not yet drawn; the effective paint area and approvals are task 3.2.

### 3.2 — Solid paint, effective area, approvals (2026-12-17)
- **Changed:**
  - Domain: new operation type `ApproveRegions` (`approve_regions`); `OperationKind::targets()`.
  - `planpaint_vision::paint`: `paint_mask` derives the effective area as a crop mask on the analysis canvas from the targets and the child policy (include all enclosed regions, none, or a selection that must lie inside a target). Ink (label 0) is never covered.
  - Facade: `Engine::paint_solid` (checks targets, then the approval policy for agents, then appends with the revision it checked), `approve_regions` (user only), `undo`, `redo`, `effective_paints` (replays the active history into masks). New error kinds `conflict` and `approval`.
  - D-024 policy details recorded in DECISIONS.md; `approve_regions` in FILE_FORMATS.md §6.
- **Tests:** mask child policies and refusals (vision); approval round trip (store); facade with PDFium: an agent is refused on a merged region, allowed after approval, refused again after the approval is undone; user paints need no approval; replay matches the reported area; candidates are open to agents, rooms closed by an agent barrier are not; stale revisions are conflicts. Workspace with PDFium: 219 passed. fmt, clippy and check-deps are clean.
- **Known limitations:**
  - Each paint names regions of one analysis. A later re-analysis does not migrate paints yet (ADR 0003 migration, later task).
  - Overlaps between paints are resolved by order at composition (3.3); `effective_paints` reports each paint's own area.
  - The agent-barrier check compares the barrier's pixels with the region's box (grown by one pixel), so it can also ask for approval of a neighbouring room.
  - Provenance is not part of the analysis identity: if the user re-runs an analysis an agent made with the same barriers, the stored barriers stay `agent`, so approval is still needed (conservative).

### 3.3 — Composition and painted PNG (2026-12-17)
- **Changed:**
  - `planpaint_raster::compose`: the reference composition (ADR 0002 decision 6). Per channel `out = base·(1−a) + base·colour/255·a`, rounded; each pixel takes the last paint covering it (paints replace, they do not stack). Masks are mapped to the output by pixel centres, so a page can be composed at any dpi.
  - Facade: `Engine::painted(dir, page, dpi, budget)` renders the page and composes its active paints (default dpi: the newest painted analysis); `Preview::export` writes the PNG.
- **Line protection:** ink carries label 0 and is never in a paint area; Multiply keeps black black, so lines and text stay visible. There are no user protection operations yet; when they come they take precedence over paints in `effective_paints`.
- **Tests:** blend arithmetic, replacement order, mask scaling (raster); with PDFium: every painted pixel equals the Multiply of its grey, every other pixel keeps its grey, ink stays black, 300 dpi covers 4× the 150 dpi area within 3 %, PNG lands in `exports/`. Workspace with PDFium: 223 passed. fmt, clippy and check-deps are clean.
- **Known limitations:** at a dpi other than the analysis dpi, edges follow the analysis pixels (nearest mapping), so they are as coarse as the analysis; anti-aliased line edges are tinted (expected with Multiply). A CLI command comes with 3.11.

### 3A review fixes (2026-12-17)
- Codex review in `docs/CODEX_3A_REVIEW.md`: 6 High; 4 fixed (agent approvals refused, streaming replay and composition within the budget, size limits checked before writing, no appends through a linked history), 2 declined with reasons recorded in D-024 (enclosed children follow their target; `actor` is not authentication).
- Tests: agent approvals refused on write and load; a full log refuses the next append untouched. Workspace with PDFium: 225 passed. fmt, clippy and check-deps are clean.
- **Stage 3A is complete.**

### 3.4 — Drawing scale (2026-12-17)
- **Changed:**
  - Domain `scale`: `DrawingScale` is a ratio `1 : N` with its source (`declared`, `detected`, `manual`) or a calibration (two page points and the real length in metres); both give metres per canonical page point (points × UserUnit, so UserUnit is included). Ranges: N in 0.01..100 000, calibration at least 1 pt long. `scale_notes` finds notes such as `1/50` or `1:100` (common architectural denominators only).
  - New operation `set_scale` (page, scale); the newest active one per page wins, so undo restores the previous scale. Format in FILE_FORMATS.md §6.
  - Facade: `Engine::set_scale` (checks the page), `page_scale`, `Engine::scale_hints` (scale notes in the page text, a hint only), `ratio` and `calibration` builders.
- **Tests:** ratio/calibration agreement, range checks and note parsing (domain); round trip and five malformed records (store); with PDFium: set, replace by calibration, undo/redo, separate pages, page and input errors. Workspace with PDFium: 230 passed. fmt, clippy and check-deps are clean.
- **Real plan:** `ezgi-cati.pdf` has no scale note in its text layer (24 words), so it needs a calibration from a known dimension; its stair notes give a tread depth (`25x17,75 cm`).
- **Known limitations:** one scale per page; viewports with their own scale (D-023) and detecting scale from dimension lines are later work. An agent may set a scale (it is recorded with the actor; it changes texture size, not what is painted).

### 3.5 — Materials and texture import (2026-12-17)
- **Changed:**
  - Domain `material`: `Material` (id, category, texture SHA-256 and size, real tile size in metres, provenance), `MaterialSource` (`bundled`, `user` or `agent`; origin URL; license as stated or `unknown`) and `PatternSettings` (scale %, rotation, offset in metres, anchor page/region/point, opacity, blend mode `multiply` or `normal`, tint, seed) with validation.
  - New operation `define_material`; the newest active definition of an id wins, so undo restores the previous one. The source kind must match the actor (`agent` for agents; `user` or `bundled` for the user). Format in FILE_FORMATS.md §5 and §6.
  - `planpaint-store-fs` `texture`: PNG (every layout, 16-bit reduced, transparency over white) and JPEG are normalized to an 8-bit RGB PNG without metadata and stored as `assets/<sha256>.png`. Limits: 32 MiB file, 25 M pixels (checked from the header before decoding), 4 px minimum side. Loading verifies the hash.
  - Facade: `define_material` (validates the request, then reads the file within the limit, imports and records), `materials`.
  - New dependency: `zune-jpeg` 0.5 (pure Rust, MIT OR Apache-2.0 OR Zlib), because textures found on the internet are mostly JPEG. `cargo deny` licenses and bans are clean.
- **Tests:** material validation (domain); PNG layouts, JPEG fixtures (generated for the test), refused inputs including a forged 10 000 x 10 000 header, content addressing and damaged-asset detection (store); round trip, provenance checks and six malformed records (history); facade define/list/redefine/undo and invalid requests writing nothing. Workspace with PDFium: 240 passed. fmt, clippy and check-deps are clean.
- **Known limitations:** textures are not yet drawn (3.6); unreferenced assets are not collected; JPEG colour profiles (ICC, CMYK) are not interpreted beyond the decoder's conversion; the MCP server does not expose materials yet (Phase 4, with path confinement for texture files).

### 3.6 — Texture fill with pattern settings (2026-12-17)
- **Changed:**
  - New operation `paint_material` (targets, child policy, material id, the full pattern settings of this paint: the material's defaults unless the caller gives its own, which is the per-region override). Format in FILE_FORMATS.md §6.
  - `planpaint_raster::compose`: `Pattern` (repeating texture placed by an affine map, bilinear sampling, tint, opacity) and `compose_paints` mixing solid and pattern paints in one pass. Blend `multiply` keeps lines and paper; `normal` puts the texture over the page and keeps the darker page pixels on top (`min`), so lines stay visible.
  - Facade: `Engine::paint_material` (same target checks and D-024 policy as solid paints, via a shared `record_paint`; needs an active material and a page scale); `Engine::painted` draws material paints. Mapping: page point → metres via the page scale, relative to the anchor (page origin, the painted area's top-left, or a point), minus the offset, turned by the rotation (counter-clockwise on the page), divided by `tile_size_m · scale%`. A non-zero seed shifts the pattern by a fixed fraction of a tile.
  - Composition uses the materials and the page scale as they are now, so redefining a material or the scale updates every paint that uses it. Texture memory counts toward the budget.
- **Tests:** mapping (unit: identity, scale %, dpi, offset, region anchor, rotation, seed); raster pattern sampling, tint, opacity and both blends; with PDFium on a striped texture at 1:50: the stripe period matches the real tile size, 200 % halves it, 90° turns the stripes, 1:100 doubles the changes, ink stays black, output is deterministic; missing scale and unknown material are input errors. Workspace with PDFium: 244 passed. fmt, clippy and check-deps are clean.
- **Known limitations:** sampling is bilinear without mipmaps, so a fine texture drawn very small can alias; one material per paint (per-region settings mean one paint per region); undoing a material definition makes later composition fail with a clear error until it is redone or the paint is undone.

### 3B review fixes (2026-12-17)
- Codex review in `docs/CODEX_3B_REVIEW.md`: 5 High, all fixed (texture sizes verified from the stored PNG and budgeted with checked arithmetic; bounded, link-free asset re-import; capped scale hints; material paints and composition each work from one history snapshot; `bundled` provenance refused while reserved).
- Workspace with PDFium: 244 passed. fmt, clippy and check-deps are clean.
- **Stage 3B is complete** (3.7 dropped by the maintainer).

### 3.8 — Layers and PNG/TIFF export (2026-12-17)
- **Maintainer decisions (2026-12-17):** layers are a visibility filter, not a fixed stack; the annotation layer shows a number per paint with a legend; TIFF is written by our own encoder.
- **Changed:**
  - Facade `Layers` (drawing, solid, material, annotations; default all but annotations) and `Engine::compose_layers` returning a `Composition` (preview, layers, legend). Order is fixed: drawing, then the paints in history order (each pixel takes the last *visible* paint, so hiding materials shows the solid paint they replaced), then annotations. Without the drawing, paints are drawn on white paper. `Engine::painted` is `compose_layers` with the default layers.
  - Legend: one `LegendEntry` per paint of a visible layer, numbered in history order (op, layer, `#rrggbb` or material id, opacity, visible pixels, label box). The number is drawn at the visible pixel farthest from other paints, ink and the edge (two-pass chessboard distance transform), so it stays inside L-shaped or two-room areas; glyph scale grows with dpi. A paint fully covered by later ones gets no label. The distance map counts toward the budget.
  - `planpaint-vision::preview::stamp_number` (the overview's digit labels with a scale parameter; overview output unchanged).
  - `planpaint-store-fs` `tiff`: baseline little-endian TIFF, 8-bit grey or RGB, Deflate with Predictor 2, ~64 KiB strips, resolution in pixels per inch; classic TIFF only (refused past 4 GiB). `ExportFormat` (`png`, `tiff`), `encode_image`, `export_image`; `Preview::export_as` and `Preview::encode`.
  - Dependency: `flate2` used directly by `planpaint-store-fs` (already in the tree through `png`; no new crate).
- **Tests:** TIFF round trip over several strips and grey/RGB, determinism, refused inputs (store); deepest-pixel anchors on an L shape (facade unit); with PDFium: default layers equal `painted`, the covered solid paint has 0 visible pixels, hiding materials restores the exact solid Multiply, no paint layers give the page, no drawing gives the colour on white, annotations change only the label box and the label sits inside the area, TIFF export matches its bytes. Manual: the exported TIFF decodes in Windows WIC to the same pixels as the PNG, at 150 dpi. Workspace with PDFium: 248 passed. fmt, clippy, check-deps and `cargo deny` are clean.
- **Known limitations:** layer visibility is an export option, not stored in the project; the "protected linework/objects" layers of PROJECT_SPEC §5.6 are not separate (ink is never painted, which covers line protection for now); labels may overlap when paints are tiny or adjacent; no BigTIFF, no ICC profile in either format. CLI `export` comes with 3.11.

### 3.9 — PDF overlay export (2026-12-17)
- **Changed:**
  - New adapter crate `planpaint-pdf-export` (ADR 0005, lopdf only): `write_overlays` writes paint into a copy of the source as an incremental update. Page contents become `[q] + original + [Q] + paint`; the paint stream maps page space with `page_to_user`; solid items are even-odd fills with an ExtGState (`/BM`, `/ca`); image items are RGB XObjects clipped by an even-odd outline. Resource names never reuse existing ones; every added name is verified. Encrypted sources are refused; signed sources (`/SigFlags` bit 1 or `/Perms`) are written and reported. The original bytes must be a prefix of the output.
  - `planpaint_raster::trace::outline`: exact pixel-edge outlines (holes, diagonal pinches), straight runs merged. Because the outline reproduces the mask exactly, every effective paint area has a faithful vector outline, so solid paints never need the raster fallback.
  - Facade `Engine::export_pdf(dir, dpi, stem, budget) -> PdfExport`: every page with active paints, composed as for the PNG (same index grid: later paints replace earlier ones, ink never covered). Solid → vector `/Multiply` fill; material → texture image at the composition dpi clipped by the outline, `/Multiply` or `/Darken` for the `normal` blend (equal to the PNG's `min(mix, page)` at any opacity). Report: revision, sizes, `signed_source`, `rasterized_textures`, per-page checks, `aligned`.
  - Validation before writing: PDFium reopens the output (same page count, same geometry per page); each painted page is rendered in colour and compared with the reference composition over the *colour* render of the source, per class (QUALITY_METRICS §1.3 core radius): painted core, unpainted core, edge band; tolerance 6/255; a page is aligned when at most 1 ‰ of each core class fails. Misalignment is reported, not refused.
  - `planpaint-pdf-pdfium`: `Worker::render_window_rgb` (colour render). `planpaint-raster`: `compose_paints_rgb` (per-channel reference over a colour page). `planpaint-store-fs`: `export_bytes`. Composition setup in `paint.rs` refactored into a shared `prepare` step.
  - Finding: PDFium rounds an image's device box outward, so float error on an exact pixel edge added a pixel and stretched the texture by one (up to 25/255 off on 5 % of the area). Images are now drawn 0.01 px inside their box; the clip stays exact.
- **Tests:** outline unit tests (exact area and even-odd membership on noise, holes, pinches); writer unit tests (content layout, shared states, inset image matrix, name collisions, signed source, bad requests); with PDFium: `apartment` with a solid and a rotated 70 % `normal` texture at 150 and 300 dpi, `apartment-combined` (Rotate 270, CropBox, UserUnit 2, white background), and the private real plan (`ezgi-cati.pdf`, AutoCAD, coloured pens): all aligned, 0 painted-core failures (max error 0–1), 0 unpainted core pixels changed, output byte-identical on repeat, original bytes a prefix; real plan +20 KB. Manual: the exported real plan and fixtures render correctly in the Windows PDF engine (`Windows.Data.Pdf`), a second viewer besides PDFium. Workspace with PDFium: 259 passed. fmt, clippy, check-deps and `cargo deny` are clean.
- **Known limitations:**
  - Outlines follow the composition pixels (staircase edges at the composition dpi; export at a higher dpi for finer edges). Under very thin vector lines a hairline of paper can show at high zoom, because ink pixels of the analysis are never painted.
  - Textures are raster images (reported as `rasterized_textures`); file size grows with painted area and dpi (apartment: +214 KB at 150 dpi, +713 KB at 300 dpi).
  - The PNG pipeline is grey: colour pens are kept in the PDF export but not in PNG/TIFF exports.
  - Not yet tested: existing transparency groups, annotations, object streams in sources, Acrobat/pdf.js/macOS viewers, a PDF validator (qpdf/veraPDF). The per-class report is the start of 3.10.

### 3C review fixes, part 1 (2026-12-17)
- Codex review of 3.8–3.9 in `docs/CODEX_3C_REVIEW.md`: 1 Critical, 6 High, all fixed (linked `exports/` refused; tracing and texture images budgeted; per-paint presence check `paints_missing`; twelve-decimal page transform; labels only on their own paint; full composition buffers budgeted). Also: Windows device names refused as export stems, checked arithmetic in the writer.
- Workspace with PDFium: 262 passed. fmt, clippy, check-deps and `cargo deny` are clean.

### 3.10 — Quality validation reports (2026-12-17)
- **Changed:**
  - Facade `Engine::quality(dir, page, dpi, budget) -> QualityReport` (`planpaint/quality/1`), truth-free, on the reference composition against the page render: `changed_outside_paint` (boundary safety, must be 0); dark pixels (any channel < 200) that got lighter (`dark_lightened`, must be 0) and their darkness ratio (line preservation); dark pixels under paint split into rims (touching unpainted pixels: anti-aliased line edges) and enclosed (lines, hatching or text the analysis took for floor, a warning per paint); visible pixels per paint and a warning for paints covered everywhere; `safe` verdict. Together with the per-class check of `export_pdf` (3.9) it covers PNG/TIFF and PDF.
  - Truth-based regression `crates/planpaint/tests/quality.rs`: four fixtures (`apartment`, `-combined`, `-grey-hairlines`, `-coloured-pens`), every top-level non-fragment region painted, scored with `metrics::export` per pixel class; goldens in `tests/visual-regression/goldens/v1/quality-*-150.json` (re-bless with `PLANPAINT_BLESS=1`).
- **Measured (150 dpi, all four fixtures):** non-room core changed 0 of 2.1 M, non-room edge changed 0 of 66 500 (no spill into walls or outside), wall darkness ratio 1.0, engine report safe with 0 lightened dark pixels. Room success 0.83: the misses are BATH's hatching fragments (not offered for painting, the known 0.7 detection failure, ~330 k pixels) and furniture and text lines inside rooms (~33 k, never painted by design). Doorways: ~4 050 of 5 823 doorway pixels painted, because rooms are joined through door openings (known merge behaviour). Real plan (`ezgi-cati.pdf`): safe, 0 pixels changed outside paint, 0 dark pixels lightened.
- **Metric note:** `metrics::export`'s `ink_preserved` expects ink inside rooms to be multiplied as a vector overlay does; the engine never paints ink, so grey ink is "lighter than expected" there (rate 0.28) while keeping its original darkness. It is recorded, not asserted; line preservation is asserted as `dark_lightened == 0`.
- **Tests:** unit test of the classes with negative controls (changed outside pixel, lightened line); fixture goldens; real-plan report. Workspace with PDFium: 264 passed. fmt, clippy, check-deps and `cargo deny` are clean.
- **Known limitations:** without truth the report cannot see paint in the wrong room (a merged region painted as one) or rooms left unpainted; those need labelled plans (2.11). No CLI command yet (3.11).

### 3.11 — CLI painting commands (2026-12-17)
- **Changed:**
  - CLI (`apps/planpaint-cli/src/paint.rs`), all with `--json` and `--expect-revision` for writes:
    - `paint --region ID[,ID] (--color #RRGGBB | --material ID) [--opacity] [--children include|exclude|IDS] [--analysis REV] [--rotation] [--scale-percent] [--blend]`; material overrides apply to the material's defaults, read at the revision the paint must still find;
    - `undo`, `redo`, `history` (every operation, `*` for active ones, the redo target);
    - `export [--format png|tiff|pdf] [--page] [--dpi] [--layers drawing,solid,material,annotations] [--out]`: PNG/TIFF return the legend and the 3.10 quality report; PDF returns the 3.9 per-page check and warns when not aligned. `--page`/`--layers` with pdf are usage errors (the PDF covers every page with its drawing).
    - `scale` and `material` (show or set the page scale; list or define materials). Not named in the task, but material paints cannot be used without them, and the facade already had both.
  - Facade: `history(dir) -> HistoryReport` (operations with actor, type, active flag, targets and a one-line summary; head, undo/redo availability) and `material_defaults(dir, id)`.
- **Tests:** `apps/planpaint-cli/tests/paint.rs`: usage errors without PDFium; with PDFium the whole workflow on `apartment` (analyze, solid paint, material without scale refused, stale `--expect-revision` is a conflict, scale, material paint with overrides, history, undo/redo, PNG with annotations, TIFF header, PDF aligned with the source as a byte prefix). Tried by hand on the real plan: two paints, undo/redo, annotated PNG with legend and "quality: safe", PDF with 0 core failures. Workspace with PDFium: 266 passed. fmt, clippy, check-deps and `cargo deny` are clean.
- **Known limitations:** pattern offset, anchor, tint and seed overrides, and material origin URL, are not exposed on the CLI (the facade takes them); `approve_regions` has no CLI command yet (agents come with Phase 4). **Phase 3 is complete.**

### Stage 3C/3D review fixes (2026-12-17)
- Codex review of 3.10–3.11 (`docs/CODEX_3D_REVIEW.md`): 5 High, all fixed. Quality is measured on the exported composition (same layers, labels, snapshot and buffers); per-paint line contrast catches dark paints that hide lines; `--format pdf --page N` is refused. Workspace with PDFium: 267 passed; fmt and clippy clean.

### 4.1 — MCP painting tools (2026-12-17)
- **Changed:** `apps/planpaint-mcp/src/paint.rs`, ten tools on the ADR 0006 contract, all recorded as the agent:
  - `paint_solid`, `paint_material` (overrides of opacity, rotation, scale % and blend apply to the material's defaults, read at the revision the paint must still find), `undo`, `redo`, `get_history`, `list_materials`, `get_scale`, `set_scale` (agents may record `detected` or `manual` ratios or a calibration; `declared` is the user's word only);
  - `get_painted_preview`: in memory, at most 1600 px (dpi chosen from the page size, at most 150), numbered labels by default, with legend and the quality report;
  - `export`: `exports/<stem>.png|tiff|pdf`, stem validated, never replaces an existing file (`conflict`), project-relative paths only; pdf with `page` or `layers` is refused.
  - `expected_revision` on every write; D-024 refusals come back as `approval` errors; strict argument keys; `approve_regions` is not exposed. Server instructions describe the painting workflow.
- **Tests:** `apps/planpaint-mcp/tests/paint.rs`: schemas strict and input errors without PDFium; with PDFium on `apartment`: candidate painted, fragment refused (`approval`), material without scale refused, stale revision a conflict, `declared` refused, scale and material paint with overrides, preview with image, legend and safe quality, PNG export and its refused overwrite, PDF aligned with the source as prefix, no absolute paths, undo/redo through history. Workspace with PDFium: 269 passed. fmt, clippy, check-deps and `cargo deny` are clean.
- **Known limitations:** agents cannot import textures (4.3) or batch paints (4.2); the export overwrite check and the write are not atomic against a concurrent writer of the same stem.

### 4.2 — Batch paints (2026-12-17)
- **Changed:**
  - Store: `append_many` writes a chain of operations (each the parent of the next) under one lock, validated first, in one synced write and one manifest publish: all or nothing, one project revision. `append` is the one-item case.
  - Facade: `Engine::paint_batch(dir, actor, Vec<PaintRequest>, expected_revision)` checks every item (targets, D-024, material, scale) at one revision, then appends them together; errors name the 1-based item (`paint 2: …`). At most `MAX_BATCH` = 100. `paint_solid` and `paint_material` are one-item batches.
  - MCP `paint_batch`: items are `paint_solid`/`paint_material` arguments plus `type`, without their own `expected_revision`; result has one revision and the ops.
- **Tests:** store (chain, one revision, nothing written for a refused item, a stale revision or an empty batch; undo per item); MCP (refused second item records nothing and is named, mixed solid/material batch at `expected_revision`, history order, per-item revision refused). Workspace with PDFium: 270 passed. fmt, clippy, check-deps and `cargo deny` are clean.
- **Known limitations:** undo goes one paint at a time, not one batch; no CLI batch command.

### 4.3 — Agent texture import from the inbox (2026-12-17)
- **Decision (maintainer):** the agent finds textures on its own, independent of the engine, and saves them into the project's `inbox/` folder; files already there (put by the user) are used as they are. No network in the engine (D-028), so no ADR for downloads; ADR 0006 amended.
- **Changed:** `apps/planpaint-mcp/src/inbox.rs`: `list_inbox` (plain `.png`/`.jpg`/`.jpeg` regular files, links skipped, sizes) and `define_material` (file by plain name, id, category, `tile_size_m`, `origin_url`, `license`, `expected_revision`; recorded with source `agent`). Server instructions explain the inbox.
- **Tests:** `apps/planpaint-mcp/tests/inbox.rs`: missing inbox lists empty; traversal names, missing files, non-images and a malformed tile size are input errors; import records agent provenance and license; the inbox file stays; a junction inbox is refused. Workspace with PDFium: 271 passed.
- **Known limitations:** the engine cannot check a stated license; pattern defaults of an agent material are the engine defaults (overrides go with each paint).

### 4.4 — Protect by region (2026-12-17)
- **Decision (maintainer):** protection is marked by region ids of an analysis, like paints.
- **Changed:**
  - Domain: `OperationKind::Protect { targets, children, on }`, stored as `protect` / `unprotect` with `{"children": …}` (FILE_FORMATS §6; an additive type). An agent may record `protect` but not `unprotect` (`AgentUnprotect`).
  - Facade: `protect(dir, actor, Protection, expected_revision)`; replay generalised (`replay_ops`) and `replay_protection`; `prepare` marks the final protection state into a one-bit-per-pixel set (`planpaint_raster::compose::mark_bits`) and clears the paint grid there, so PNG/TIFF, the PDF overlay, legends and the quality report all respect it. Protection never counts as approval.
  - CLI `protect` / `unprotect`; MCP `protect` (no `unprotect` tool).
- **Tests:** store round trip and agent refusal; facade (`crates/planpaint/tests/protect.rs`): an earlier paint is hidden, a later batch paint of the same region stays hidden while another region paints, PDF has one fill and aligns, agent unprotect refused, user unprotect restores, undo re-protects, history types; CLI protect/unprotect; MCP protect by the agent on a region it may not paint. Workspace with PDFium: 273 passed. fmt, clippy, check-deps and `cargo deny` are clean.
- **Known limitations:** a paint entirely inside protection is recorded and reported with its unclipped pixel count (the preview and legend show 0 visible pixels); `effective_paints` lists paints without clipping.

### 4.5 — CLI and MCP documentation (2026-12-17)
- **Changed:** `docs/CLI.md` (setup on Windows, conventions, exit codes and error kinds, workflow, every command with its JSON fields, quality report, PDF export, policies) and `docs/MCP.md` (setup for Claude Code and Claude Desktop, scope and safety, every tool with arguments and results, error kinds with what an agent should do, a sample session). Linked from the README. Responses were reviewed for compactness: region lists are paged, images are capped, previews never write files; no change needed.
- **Tests:** documentation only; tool and argument lists checked against `tools/list` and `planpaint --help`.

### Stage 4A review fixes (2026-12-17)
- Codex review of 4.1–4.4 (`docs/CODEX_4A_REVIEW.md`): 8 High. Fixed: agents undo/redo only their own operations; a failed batch write is cut again; MCP exports reserve their name atomically; a batch resolves the latest analysis once; stale `define_material` is refused before writing the texture; protection is marked conservatively across resolutions. Partial: crash between batch write and publish (3.1 limitation). Backlog before public beta: hard links; analysis decoding in the memory budget.

### 4.6 — Agent workflow test (2026-12-17)
- **Changed:** `apps/planpaint-mcp/tests/workflow.rs`: a scripted agent drives one live server session (request, wait for the reply, choose the next step from it) through the docs/MCP.md sample: list and inspect, analyze, overview, region list and preview, `set_scale` detected, inbox texture with provenance, `protect`, an all-or-nothing `paint_batch` refused for an unapproved region, then a solid, a rotated material and a paint of the protected room in one batch; painted preview with legend and `quality.safe`; a too-dark paint that the report marks unsafe, undone; PDF export aligned with the source as prefix, numbered PNG sheet, refused overwrite; the source file untouched.
- **Found and fixed:** a `#303030` floor under black lines kept 11 % of the line contrast and was still "safe"; `CONTRAST_MIN` raised from 0.1 to 0.2 (real-plan light colours keep 41–59 %).
- **Tests:** workspace with PDFium: 276 passed; fmt, clippy, check-deps and `cargo deny` are clean.
- **Phase 4 exit criterion met:** an MCP client completes a sample colouring workflow without direct pixel manipulation.

## Rules

- Do not implement future-phase features just because they seem convenient.
- Do not introduce a dependency without explaining why it is needed.
- Do not silently change an accepted decision.
- If a task reveals a conflict in the specification, stop and propose an update before implementing a broad change.
