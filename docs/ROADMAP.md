# Roadmap

Status values: `PLANNED`, `IN_PROGRESS`, `BLOCKED`, `DONE`. Dates are intentionally omitted until work cadence is known.

## Phase 0 — Architecture validation

**Goal:** remove high-risk unknowns before building the full engine. Spike code lives in `spikes/` and is expected to be thrown away; only the coordinate types and the synthetic fixture generator may graduate into Phase 1.

- [x] Confirm license and dependency distribution constraints (D-010, D-016).
- [x] Minimal Cargo workspace skeleton for spikes and the fixture generator.
- [x] Synthetic plan fixture generator with ground-truth masks.
- [x] Validate PDF import/rendering on representative PDFs, including tiled rendering and vector/text extraction (D-013).
- [x] Define page/raster coordinate transforms, including rotation, crop boxes, and UserUnit (D-017).
- [x] Compare PDF overlay export strategies and verify line/text preservation (D-018).
- [x] Rust-native region detection spike with baseline metrics (D-014, D-026).
- [x] Decide the initial supported OS/build matrix.
- [x] Write ADRs for D-017 to D-021 and record decisions in `DECISIONS.md`.

**Exit criteria:** short architecture report, tested proof-of-concepts, every Critical finding in `TECHNICAL_REVIEW.md` has an accepted ADR or an explicit deferral, and no unresolved blocker for the MVP.

## Phase 1 — Project and PDF foundation

**Goal:** create a usable headless project pipeline on the architecture validated in Phase 0 (`docs/PHASE0_REPORT.md`).

- [x] Create the production Cargo workspace per ADR 0005: domain, raster, application, pdf-pdfium, testkit and cli first; allowed-dependency check in `xtask`; CI on Windows x64 (D-012) with license and advisory checks.
- [x] Promote typed geometry and `PageGeometry` from `spikes/coordinates` into `planpaint-domain` (ADR 0001).
- [x] PDFium adapter: a single worker thread owns the library (ADR 0004); fix or avoid the binding length mismatch (Codex F01); the lopdf metadata reader is cross-checked against PDFium; invalid pages are rejected.
- [x] Implement project metadata and versioned schema per ADR 0003: managed source copy, content-addressed assets, append-only log skeleton.
- [x] Render a page at a configurable DPI with a recorded render profile (including the tile grid); tiled rendering under a memory budget.
- [x] Export a rendered page to PNG.
- [x] CLI commands: project create, import, inspect, render, export.
- [x] Metrics module in testkit per `docs/QUALITY_METRICS.md`, with negative controls; first golden baselines.
- [x] Integration tests for import/render/export, plus determinism tests (run twice, compare hashes).
- [x] Vector-evidence experiment on a real floor plan (needs a maintainer-provided PDF), to feed the Phase 2 design.

**Exit criteria:** a PDF can be opened, rendered, and exported repeatably through CLI; the D-013 blockers are resolved, so D-013 can be accepted.

## Phase 2 — Vision and region detection

**Goal:** detect candidate paintable regions without destructive changes.

- [x] Preprocessing profiles.
- [x] Line and boundary detection (raster; vector/text evidence where available, per D-022).
- [x] Conservative gap analysis and proposed barriers.
- [x] Connected-component/candidate-region extraction with containment hierarchy.
- [x] Region IDs and metadata.
- [x] Label-map and mask storage.
- [x] Region preview and annotated overview generation.
- [x] Confidence features and uncertainty states.
- [x] Region split/merge/refine and barrier primitives.
- [x] Visual regression test set, including one real plan with maintainer-labelled rooms (task 2.11).
- [x] Thin MCP slice: open project, inspect page, list regions (validates DTOs with an agent client; D-025).

**Exit criteria:** regions are inspectable and masks can be evaluated against ground truth fixtures.

## Phase 3 — Painting and composition

**Goal:** apply colors and materials while protecting drawing details.

- [x] Solid color fill.
- [x] Material schema (physical units, D-023). No bundled catalog (D-028 amended).
- [x] Texture import from user files and agent-fetched files, with provenance and license (D-028).
- [x] Texture mapping with pattern settings: angle, scale %, offset, anchor, opacity, tint, blend mode, seed (D-028).
- [x] Mask-aware clipping (exact outlines of the effective paint area, task 3.9).
- [x] Boundary safety and line protection (measured, task 3.10; user protection operations come with the Phase 4 `protect` tool).
- [x] Layer composition (visibility of drawing, solid, material and annotation layers).
- [x] Approval policy enforcement (D-024).
- [x] Operation history and undo/redo.
- [x] Quality validation reports.
- [x] PNG/TIFF export as appropriate.
- [x] PDF overlay export with reopen and alignment validation (D-018, D-025).

**Exit criteria:** representative plans can be colored with measured boundary and line-preservation quality, and exported to PNG and aligned PDF.

## Phase 4 — Agent interfaces

**Goal:** expose stable engine capabilities to automation and AI agents.

- [x] CLI command contract and help documentation (docs/CLI.md, docs/MCP.md).
- [x] Full MCP server adapter (ADR 0006 transport; tasks 2.12, 4.1–4.4).
- [x] Tools for open/inspect/detect/list/preview/paint/protect/undo/status/export (tasks 2.12, 4.1, 4.4).
- [x] Batch operations (task 4.2).
- [x] Compact structured responses.
- [x] Tool input validation, project-root scoping, and path safety (ADR 0006).
- [x] End-to-end agent workflow tests using mocked tool calls (task 4.6).

**Exit criteria:** an MCP-compatible client can complete a sample coloring workflow without direct pixel manipulation.

## Phase 5 — Stabilization and public beta

- [ ] License selection and third-party notices.
- [ ] Dependency audit.
- [ ] Cross-platform build verification.
- [ ] Performance and memory benchmarks.
- [ ] Documentation and examples.
- [ ] Crash/error recovery tests.
- [ ] Release packaging.
- [ ] Public issue templates and contribution guide update.

**Exit criteria:** reproducible builds, documented limitations, tested sample workflow, and release checklist complete.

## Phase 6 — Desktop GUI

**Goal:** add a human correction and review interface using the same application API.

- [ ] Choose GUI stack after a rendering/input prototype.
- [ ] Canvas viewport with pan/zoom.
- [ ] Region selection and mask overlay.
- [ ] Layer and material panels.
- [ ] Manual mask correction.
- [x] Operation history and undo/redo.
- [ ] Job progress and cancellation.
- [ ] Preview/export controls.

## Phase 7 — Extensibility

- [ ] Stable processor extension API.
- [ ] Material pack format and validation.
- [ ] Optional WASM sandbox evaluation.
- [ ] Additional document formats.
- [ ] Optional web interface.
- [ ] Plugin compatibility/version policy.

Do not start Phase 6 or 7 by compromising the stability of the core interfaces.
