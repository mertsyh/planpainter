# Architecture Decision Records

This file records decisions and unresolved questions. Update it whenever a decision is made. For major changes, add a dated ADR under `docs/adr/` (see `docs/adr/README.md`).

## Decision status

- `ACCEPTED`: approved and should be followed.
- `PROPOSED`: recommended, but not yet approved. A note "direction approved" means the maintainer approved the direction; the final details still need Phase 0 evidence and an ADR before the status becomes `ACCEPTED`.
- `OPEN`: requires a decision or technical spike.
- `SUPERSEDED`: replaced by a later decision.

## Current decisions

### D-001 — Product scope
**Status:** ACCEPTED  
PlanPaint is a specialized architectural-plan coloring engine, not a general-purpose image editor.

### D-002 — Local-first processing
**Status:** ACCEPTED  
Core document processing and painting must work locally without a cloud AI service.

### D-003 — Agent-agnostic architecture
**Status:** ACCEPTED  
The core must not depend on Codex, Claude, GPT, or any specific agent. Shared documentation and stable interfaces are the source of truth.

### D-004 — Headless-first, GUI-capable
**Status:** ACCEPTED  
CLI and MCP are initial interfaces. A future GUI must reuse the same application use cases and core; it must not contain a separate painting implementation.

### D-005 — Hybrid region workflow
**Status:** ACCEPTED  
The engine detects candidate regions and computes geometry/confidence. An agent or human can classify and approve operations. Detection, classification, approval, and rendering remain separate steps.

### D-006 — Quality-first
**Status:** ACCEPTED  
Boundary accuracy, line preservation, mask correctness, material appearance, and export fidelity take priority over premature speed optimization.

### D-007 — Rust implementation
**Status:** ACCEPTED (2026-12-16, review item A-01)  
Rust is the primary implementation language. The native dependency strategy (PDFium distribution, optional native adapters) is decided separately in D-013 and D-014.

### D-008 — Modular ports-and-adapters architecture
**Status:** ACCEPTED  
Domain and application logic remain independent of CLI, MCP, GUI, PDF library, and AI provider details.

### D-009 — GUI framework
**Status:** ACCEPTED (maintainer, 2026-12-21)  
Native Rust with `egui` + `wgpu` (`eframe`), in `apps/planpaint-desktop`, calling the facade directly. Chosen after the G1 viewport prototype; measurements and reasons in ADR 0007. (Earlier: OPEN, deferred to Phase 6; candidates Tauri + React, egui.)

### D-010 — License
**Status:** ACCEPTED (maintainer, 2026-12-16)  
Dual license `MIT OR Apache-2.0` (`LICENSE-MIT`, `LICENSE-APACHE`). Contributions are accepted under the same dual license. Third-party components, including PDFium binaries, keep their own licenses and notices. Dependency rule: D-016.

### D-011 — Plugin system
**Status:** PROPOSED  
Design extension boundaries, but do not implement dynamic plugin loading in the MVP. Evaluate WASM sandboxing later. Avoid arbitrary native plugin loading initially.

### D-012 — Platform support
**Status:** ACCEPTED (maintainer, 2026-12-16)  
Windows x64 is the only supported platform initially. The architecture stays portable: no Windows-only APIs outside adapters and dev tooling. Linux and macOS are added when CI and PDFium packaging for them are validated.

### D-013 — PDF implementation
**Status:** PROPOSED — direction approved (2026-12-16, review item A-03). The maintainer kept it Proposed on 2026-12-16 after the Phase 0 spike, pending: ~~a fix for the binding's Windows `c_ulong` length mismatch (Codex 0.4 F01)~~ avoided in task 1.3 (custom file access, no `FPDF_LoadMemDocument*`); ~~path-coordinate verification~~ done in task 2.7 (fixtures exact to 0.01 pt, nested forms, real plans 0.99 ink alignment); and a test on a representative real floor plan (rendering checked in 1.10, quality not yet measured).  
PDFium (via a maintained Rust binding) for page inspection, rendering, and vector/text extraction. The adapter must be tile-capable, run PDFium calls on a single dedicated worker (PDFium is not thread-safe), and record the pinned PDFium version in render metadata. The export-writing technology (for example a pure-Rust PDF writer using incremental update) is chosen by the Phase 0 export spike. Still to validate: binary distribution, packaging per platform, fidelity on representative PDFs. See TR-12.

### D-014 — Vision implementation
**Status:** ACCEPTED (amended 2026-12-16, review item A-02)  
Rust-native image analysis by default (for example `image`, `imageproc`, `geo`, plus focused custom code). OpenCV may be added **only** as an optional, feature-gated adapter crate, and only after a benchmark shows a measurable quality or performance gap. OpenCV types must never appear in domain/application interfaces. See TR-13.

### D-015 — Initial GUI policy
**Status:** ACCEPTED  
No GUI is required for the MVP. GUI readiness is required in the architecture.

### D-016 — Interim dependency licensing rule
**Status:** ACCEPTED (2026-12-16, review item A-13)  
Until D-010 is decided, no copyleft-licensed library (GPL, LGPL, AGPL, or similar) may be linked into any PlanPaint crate. Copyleft tools may be used only as external, unlinked validation tools in tests/CI, and only if documented. Run a license check (for example `cargo-deny`) once the workspace exists. See TR-32.

### D-017 — Canonical coordinate system
**Status:** PROPOSED — direction approved (A-04). Detailed ADR: `docs/adr/0001-canonical-coordinate-system.md`. Sub-decision ACCEPTED (maintainer, 2026-12-16): pages with invalid geometry (Rotate not a multiple of 90, non-positive UserUnit, empty box, CropBox outside MediaBox) are rejected with an explicit per-page error, never silently corrected.  
Canonical page space: displayed page (after `/Rotate`), CropBox-relative, origin top-left, y-down, units = PDF points × UserUnit, `f64`. Raster space is derived by an affine transform with pixel centres at +0.5. A stored matrix maps canonical page space to PDF user space for export. Coordinates are typed by space in Rust. See TR-24.

### D-018 — PDF export strategy
**Status:** PROPOSED — direction approved (A-05). Detailed ADR: `docs/adr/0002-pdf-export-strategy.md` (spike 0.6 supports the default; a check in other viewers is still needed).  
Expected default: paint added above the original page content with a Multiply blend mode, written via incremental update so original bytes are unchanged. Raster overlay with soft mask is the fallback; full rasterization is a last resort and must be reported. Raster (PNG) output uses the same multiply semantics. See TR-22.

### D-019 — Project, region, and history model
**Status:** PROPOSED — direction approved (A-06). Detailed ADR: `docs/adr/0003-project-region-history-model.md`.  
Immutable analysis revisions; region references are `(analysis_revision, region_id)`; append-only operation log (barriers, mask edits, classifications, approvals, paints) with undo/redo as a head pointer; content-addressed immutable assets; one label map per page and revision plus cropped masks and vector outlines; region containment hierarchy; barrier (virtual wall) edits; overlap-based migration between analysis revisions with `needs_review` flags; authoritative data separated from a deletable `cache/`; namespaced `extensions` fields. See TR-03, TR-04, TR-16, TR-25, TR-26, TR-28.

### D-020 — Execution model
**Status:** PROPOSED — direction approved (A-07). Detailed ADR: `docs/adr/0004-execution-model.md`.  
Domain and application are synchronous and CPU-bound, with explicit cancellation tokens and an `EventSink` for progress and change events. A job runner owns worker threads. Async runtimes (for example tokio for MCP) stay in adapters. See TR-19, TR-09.

### D-021 — Crate structure
**Status:** PROPOSED — direction approved (A-08). Detailed ADR: `docs/adr/0005-crate-structure.md`; finalize when the Phase 1 workspace is created.  
`planpaint-` prefixed crates; no crate named `core`; one `planpaint` facade crate for apps and the future GUI; a small shared raster crate; adapters named by technology; `automation`, `plugin-api`, and a separate `materials` crate deferred until they have content; an allowed-dependency table enforced in CI. See TR-11, TR-07.

### D-022 — Vector/text-assisted analysis
**Status:** ACCEPTED (A-09; spec §5.2 updated)  
Analysis may use vector paths and text runs from the PDF when available; raster detection remains the MVP baseline and the fallback for scanned or flattened PDFs. Ports and the region model must accept evidence from several sources from the start. See TR-01.

### D-023 — Drawing scale and physical material units
**Status:** ACCEPTED (A-10; spec §5.5 updated)  
Pages/viewports carry a drawing scale with its source (declared, detected, calibrated, manual). Material scale is defined in real-world units. See TR-02.

### D-024 — Approval policy and project locking
**Status:** PROPOSED — direction approved (A-11)  
Paint operations on unapproved regions fail unless the active approval policy allows them; approvals are recorded with the actor. A single-writer lock and optimistic revision checks protect projects from concurrent writers. See TR-05, TR-06.
Policy settled with the maintainer (2026-12-17; task 3.2):
- A user may paint any region; a user paint counts as an approval of its targets.
- An agent may paint regions the assessment calls `candidate`, except those touched by a barrier the agent placed. Every other region (fragment, merged, on the page border) needs an approval first: an `approve_regions` operation or a user paint in the active history. Undoing an approval withdraws it.
- Only a user may record an approval; the MCP server does not expose approvals.
- Gap proposals take effect only when passed back as barriers; regions closed by agent-placed barriers fall under the rule above.
- Approval is per target. Regions enclosed by a target follow its child policy without their own approval: they lie inside the target, so they cannot spread a paint past it (Codex 3A review, finding 1).
- The policy is enforced when an operation is recorded. The `actor` field in `history.jsonl` is a record, not authentication; replay does not re-check it (Codex 3A review, finding 3). Agent approvals are refused on write and on load.

**Amendment (maintainer, 2026-12-18, after the agent run on `ezgi-cati.pdf`):** the agent decides. An agent may paint any region (candidate, fragment, merged, closed by its own barrier) without approval; region states are hints from the segmenter. Protection stays the user's hard limit, agents still cannot lift it or undo the user's operations, and approvals remain recordable by users but no longer gate paints. Agents never add text, labels, legends or extra sheets: exports carry no labels and the MCP instructions forbid presentation copies made with other tools. Reason: the run left stairs and furniture unpainted under the approval gate and produced its own captioned presentation sheet, while the same agent paints plans consistently in an image editor when it decides itself.

### D-025 — Roadmap adjustments
**Status:** ACCEPTED (A-12; ROADMAP updated)  
PDF overlay export is scheduled in Phase 3. A thin MCP slice (open/inspect/list regions) is added at the end of Phase 2. See TR-10a, TR-10c.

**Amendment (maintainer, 2026-12-21):** the desktop GUI (Roadmap Phase 6, plan in `docs/DESKTOP_GUI_PLAN.md`, phases G0–G7) starts now, before Phase 5 (beta packaging), which stays on hold; its packaging items move into G7. D-009 stays open until the G1 prototype.

### D-026 — Analysis resolution separate from output resolution
**Status:** PROPOSED — direction approved (A-14); finalize with Phase 0 memory and vision measurements  
Region analysis may run at a lower DPI than final compositing; geometry is carried in canonical page space between them. See TR-15.

### D-027 — MCP filesystem scope and transport
**Status:** PROPOSED (ADR 0006)  
The MCP server works inside one configured root. Tools name projects by plain directory names, results report project-relative paths, and the only transport is stdio. The thin slice uses a small synchronous JSON-RPC loop, not `rmcp`. See TR-20.

### D-028 — Material sources and pattern settings
**Status:** PROPOSED — direction approved by the maintainer (2026-12-17); details settled in Phase 3  
Painting uses textures and materials, not only solid colours.
- **Sources:** images the user provides, and images an agent finds on the internet. (Amended 2026-12-17 by the maintainer: no bundled or procedurally generated catalog; the `bundled` source kind stays reserved in the format.) The engine never downloads: an agent fetches the file itself and imports it like a user image, so the engine keeps working offline. Imported textures are copied into the project, content-addressed, with provenance (bundled, user or agent; origin URL and stated license when known). Bundled textures must have licenses compatible with D-016; for agent-found images the license is recorded as given or as unknown. Over MCP an agent imports only from the project's `inbox/` folder by plain file name (task 4.3, ADR 0006 amendment).
- **Pattern settings**, comparable to an image editor's pattern overlay: angle (direction), scale as a percentage on top of the physical tile size (D-023), offset (x, y), alignment anchor (page, region or a chosen point), opacity, tint, blend mode (limited set), and a seed for any random variation. Settings are stored with each paint operation and can be changed and replayed later.

## Required ADR template

For a major decision, create `docs/adr/NNNN-short-title.md`:

```markdown
# ADR NNNN: Title

- Status: Proposed | Accepted | Rejected | Superseded
- Date:
- Decision owners:

## Context
What problem or constraint requires a decision?

## Options
What realistic alternatives were considered?

## Decision
What was selected?

## Consequences
Benefits, trade-offs, migration impact, and follow-up work.
```
