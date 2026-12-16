# Architecture

**Style:** modular, ports-and-adapters / clean architecture  
**Constraint:** the domain and application core must not depend on CLI, MCP, desktop UI, a specific AI provider, or a specific PDF library.

## 1. High-level dependency direction

```text
CLI adapter ─────┐
MCP adapter ─────┼──> Application use cases ───> Domain model
Desktop UI ──────┘             │                      │
                               v                      v
                         Ports/interfaces <── Core rules
                               │
                 ┌─────────────┼──────────────┐
                 v             v              v
             PDF adapter  Vision adapter  Storage adapter
                               │
                               v
                         Render/material engines
```

Dependencies point inward. Domain types must not import OpenCV, PDFium, MCP SDK types, React/Tauri types, or vendor AI SDKs.

> **Under revision.** The diagram above and the layout below are being revised under D-019, D-020, and D-021 (see `TECHNICAL_REVIEW.md` TR-07, TR-11, TR-19). Approved direction: `planpaint-` prefixed crates; no crate named `core`; one `planpaint` facade crate that apps and the future GUI depend on; a small shared raster crate; port traits defined in the application crate; adapters named by technology; a synchronous core with async kept in adapters; deferred `automation`, `plugin-api`, and `materials` crates. Rendering is engine logic, not a dependent of the vision adapter. The final layout will be written in the crate ADR when the Phase 1 workspace is created.

## 2. Proposed workspace layout

```text
planpaint/
├── Cargo.toml
├── README.md
├── CONTRIBUTING.md
├── SECURITY.md
├── docs/
├── apps/
│   ├── cli/
│   └── mcp-server/
├── crates/
│   ├── domain/
│   ├── application/
│   ├── core/
│   ├── vision/
│   ├── rendering/
│   ├── materials/
│   ├── pdf/
│   ├── storage/
│   ├── automation/
│   └── plugin-api/
├── assets/
│   ├── materials/
│   └── textures/
├── schemas/
├── tests/
│   ├── fixtures/
│   ├── integration/
│   └── visual-regression/
└── examples/
```

A future GUI can be added under `apps/desktop/` without moving the engine.

## 3. Crate responsibilities

### `domain`
Pure business concepts and invariants:
- Project, document/page references.
- Region and mask metadata.
- Layer and material definitions.
- Paint operations and history records.
- Coordinate and geometry types.
- Validation rules that do not require image-processing libraries.

Must remain lightweight and framework-independent.

### `application`
Use cases and orchestration:
- Create/open project.
- Import document.
- Analyze page.
- List/inspect regions.
- Apply color/material.
- Protect or edit region.
- Undo/redo.
- Export.
- Job status and cancellation.

Depends on domain and abstract ports, not concrete adapters.

### `core`
Public facade and stable application API. Re-exports supported use cases and stable types. Avoid turning this crate into a dumping ground.

### `vision`
Image analysis implementations:
- Preprocessing.
- Line/boundary detection.
- Gap analysis.
- Candidate segmentation.
- Mask generation and refinement.
- Region confidence features.

### `rendering`
Deterministic raster composition:
- Mask clipping.
- Color fill.
- Texture mapping.
- Blending.
- Line/object preservation.
- Final page composition.

### `materials`
Material schema, validation, built-in material catalog, texture metadata, and versioning.

### `pdf`
PDF import, page inspection, rendering, and export adapters. Keep PDF-library-specific types inside this crate.

### `storage`
Project persistence, cache, asset references, atomic writes, and migrations.

### `automation`
Batch jobs, pipelines, operation sequences, and reusable profiles. Keep AI-provider logic out of this crate.

### `plugin-api`
Future extension contracts. In the MVP this may contain only stable traits/types or remain minimal. Do not implement arbitrary native plugin loading prematurely.

### `apps/cli`
Human- and script-facing command-line interface. It calls application use cases.

### `apps/mcp-server`
MCP tools mapped to application use cases. MCP schemas and transport details stay here.

## 4. Ports and adapters

Define narrow ports where an application use case needs an external capability. Likely ports:
- `DocumentImporter`
- `PageRenderer`
- `RegionDetector`
- `MaskStore`
- `ProjectRepository`
- `MaterialRepository`
- `PageExporter`
- `JobRunner` (only if needed)

Do not create abstractions for every function. Introduce a port when it protects a meaningful boundary or enables testing/replacement.

## 5. Coordinate system

Define one canonical internal coordinate system and document it before implementing geometry:
- Page-space coordinates should use a stable normalized or physical coordinate representation.
- Raster-space coordinates are derived from page-space using recorded render parameters.
- Every mask and region must identify its page and coordinate transform.
- Account for page rotation, crop/media boxes, DPI, and pixel origin convention.
- Never pass ambiguous bare `[x, y]` values across public interfaces without declaring coordinate space.

A coordinate spike is a Phase 0 requirement.

## 6. Project state and persistence

A project should reference:
- Immutable source document (or a managed copy).
- Page metadata and render profile.
- Analysis revision.
- Region metadata and mask assets.
- Materials and layers.
- Operation history.
- Export records.

Use explicit schema versions and migrations. Avoid relying on internal Rust struct serialization as a forever-stable public file format.

## 7. Job model

Long-running operations should support:
- Job ID.
- Queued/running/succeeded/failed/cancelled state.
- Progress stage and optional percentage.
- Structured error details.
- Cancellation request.
- Result references.

CLI and MCP can expose this same model. A future GUI can subscribe/poll without changing the engine.

## 8. Error model

Errors should be typed internally and mapped to stable, safe error responses at adapter boundaries. Include context such as page number, region ID, operation ID, and stage. Do not leak arbitrary local filesystem details through MCP responses unless explicitly requested and authorized.

## 9. Determinism

Where feasible:
- Fix algorithm parameters in versioned analysis profiles.
- Record engine and algorithm versions.
- Record material versions and operation parameters.
- Avoid random texture placement unless seeded and recorded.
- Provide visual regression tests with documented tolerances.

## 10. GUI readiness

Do not build the GUI now, but preserve these capabilities:
- Non-blocking jobs.
- Region and layer query APIs.
- Preview generation at multiple resolutions.
- Explicit selection and mask-edit operations.
- Undo/redo through application commands.
- Progress and event reporting.

The GUI must be another client of the application API, not a second implementation of painting logic.
