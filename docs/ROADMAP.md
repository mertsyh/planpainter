# Roadmap

Status values: `PLANNED`, `IN_PROGRESS`, `BLOCKED`, `DONE`. Dates are intentionally omitted until work cadence is known.

## Phase 0 — Architecture validation

**Goal:** remove high-risk unknowns before building the full engine. Spike code lives in `spikes/` and is expected to be thrown away; only the coordinate types and the synthetic fixture generator may graduate into Phase 1.

- [ ] Confirm license and dependency distribution constraints (D-010, D-016).
- [ ] Minimal Cargo workspace skeleton for spikes and the fixture generator.
- [ ] Synthetic plan fixture generator with ground-truth masks.
- [ ] Validate PDF import/rendering on representative PDFs, including tiled rendering and vector/text extraction (D-013).
- [ ] Define page/raster coordinate transforms, including rotation, crop boxes, and UserUnit (D-017).
- [ ] Compare PDF overlay export strategies and verify line/text preservation (D-018).
- [ ] Rust-native region detection spike with baseline metrics (D-014, D-026).
- [ ] Decide the initial supported OS/build matrix.
- [ ] Write ADRs for D-017 to D-021 and record decisions in `DECISIONS.md`.

**Exit criteria:** short architecture report, tested proof-of-concepts, every Critical finding in `TECHNICAL_REVIEW.md` has an accepted ADR or an explicit deferral, and no unresolved blocker for the MVP.

## Phase 1 — Project and PDF foundation

**Goal:** create a usable headless project pipeline.

- [ ] Create the production Cargo workspace (per D-021) and CI, including license/advisory checks.
- [ ] Implement project metadata and versioned schema (per D-019).
- [ ] Import PDF and inspect page metadata.
- [ ] Render page to configurable raster resolution.
- [ ] Save source references, render metadata, and cache.
- [ ] Export a rendered page to PNG.
- [ ] Add CLI commands for project creation, import, inspect, render, and export.
- [ ] Add integration tests for import/render/export.

**Exit criteria:** a PDF can be opened, rendered, and exported repeatably through CLI.

## Phase 2 — Vision and region detection

**Goal:** detect candidate paintable regions without destructive changes.

- [ ] Preprocessing profiles.
- [ ] Line and boundary detection (raster; vector/text evidence where available, per D-022).
- [ ] Conservative gap analysis and proposed barriers.
- [ ] Connected-component/candidate-region extraction with containment hierarchy.
- [ ] Region IDs and metadata.
- [ ] Label-map and mask storage.
- [ ] Region preview and annotated overview generation.
- [ ] Confidence features and uncertainty states.
- [ ] Region split/merge/refine and barrier primitives.
- [ ] Visual regression test set.
- [ ] Thin MCP slice: open project, inspect page, list regions (validates DTOs with an agent client; D-025).

**Exit criteria:** regions are inspectable and masks can be evaluated against ground truth fixtures.

## Phase 3 — Painting and composition

**Goal:** apply colors and materials while protecting drawing details.

- [ ] Solid color fill.
- [ ] Material schema and catalog (physical units, D-023).
- [ ] Texture mapping with recorded scale/rotation/seed.
- [ ] Mask-aware clipping.
- [ ] Boundary safety and line protection.
- [ ] Layer composition.
- [ ] Approval policy enforcement (D-024).
- [ ] Operation history and undo/redo.
- [ ] Quality validation reports.
- [ ] PNG/TIFF export as appropriate.
- [ ] PDF overlay export with reopen and alignment validation (D-018, D-025).

**Exit criteria:** representative plans can be colored with measured boundary and line-preservation quality, and exported to PNG and aligned PDF.

## Phase 4 — Agent interfaces

**Goal:** expose stable engine capabilities to automation and AI agents.

- [ ] CLI command contract and help documentation.
- [ ] Full MCP server adapter.
- [ ] Tools for open/inspect/detect/list/preview/paint/protect/undo/status/export.
- [ ] Batch operations.
- [ ] Compact structured responses.
- [ ] Tool input validation, project-root scoping, and path safety.
- [ ] End-to-end agent workflow tests using mocked tool calls.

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
- [ ] Operation history and undo/redo.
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
