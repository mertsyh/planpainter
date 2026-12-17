# PlanPaint Engine — Product and Technical Specification

**Document status:** Draft 0.1  
**Project stage:** Pre-development  
**Primary product goal:** A reliable local engine for high-quality architectural plan coloring, exposed to both humans and AI agents.

## 1. Problem statement

The current workflow uses general-purpose image-editing software and an AI agent connected through automation or an MCP integration. This workflow can be costly in tokens and resources, requires a full desktop editor, and may involve repeated image inspection and manual interaction.

PlanPaint should implement only the capabilities needed for architectural plan coloring. It should not attempt to become a general-purpose Photoshop replacement.

## 2. Product goals

1. Import PDF architectural plans and create a stable working project.
2. Detect candidate enclosed regions and protected drawing elements.
3. Let an AI agent classify regions while keeping pixel-level processing local.
4. Apply solid colors, material textures, and controlled overlays to selected regions.
5. Preserve original linework, text, dimensions, furniture, symbols, and other protected elements.
6. Provide deterministic, reversible operations.
7. Export high-quality raster outputs and PDF outputs.
8. Expose the same application capabilities through CLI and MCP.
9. Keep the core independent from CLI, MCP, and any future GUI framework.
10. Make the codebase suitable for public contributions and future extension.

## 3. Non-goals for the initial release

- General-purpose photo editing.
- Replacing a full CAD/BIM application.
- Automatic architectural understanding with guaranteed semantic correctness.
- Generative redesign of floor plans.
- Cloud-hosted processing as a requirement.
- A full desktop GUI in the first MVP.
- Arbitrary third-party native plugins in the first release.
- Editing every possible PDF structure perfectly.

## 4. Primary users and workflows

### 4.1 AI-agent-assisted workflow

An agent opens a project, requests a compact analysis, reviews region metadata and selected previews, assigns semantic labels and materials, then asks the engine to apply operations and export.

The agent should not receive full-resolution images or raw masks unless explicitly needed. Region IDs, geometry summaries, confidence values, and small previews are preferred.

### 4.2 Human workflow

Initially, humans may use the CLI and inspect generated previews. A future desktop application should support opening plans, zooming/panning, selecting regions, correcting masks, assigning materials, reviewing layers, undoing operations, and exporting.

### 4.3 Batch workflow

A future batch mode should process multiple plans using reusable material profiles and automation scripts.

## 5. Core product requirements

### 5.1 Document import and rendering

- Import PDF documents, initially prioritizing single-page and multi-page architectural plan PDFs.
- Inspect page dimensions, rotation, media/crop boxes, and available text/vector information where supported.
- Render at a configurable resolution/DPI.
- Retain a reference to the immutable original document.
- Record render parameters and coordinate transforms.
- Support a clear failure report for unsupported or malformed PDFs.

### 5.2 Region detection

- Detect candidate enclosed regions from rendered page imagery. This raster path is the MVP baseline and the fallback for scanned or flattened PDFs.
- Where the PDF provides them, use vector paths and text runs as additional evidence (exact wall geometry, room labels, text/dimension protection). Ports and the region model must accept evidence from several sources (raster, vector, text, manual) from the start (D-022).
- Represent region containment (a room containing furniture or text islands) so that operations can include or exclude enclosed child regions.
- Support barrier edits (virtual wall segments in page space) to close gaps such as door openings before segmentation; auto-detected gap closures are proposals that require approval.
- Preserve small architectural details during preprocessing.
- Identify likely boundary lines and potential gaps.
- Generate stable region IDs within a project revision.
- Store region geometry, area, bounds, centroid, mask reference, and confidence metadata.
- Support uncertain, merged, fragmented, or open regions as explicit states.
- Never assume every connected component is a semantic room or floor surface.

### 5.3 Hybrid classification

The engine performs deterministic image analysis and proposes candidate regions. An AI agent may classify candidates as floor, wall, stair, furniture, text, unknown, etc.

The engine must distinguish:
- **Detection:** pixel/geometry-derived candidate region.
- **Classification:** semantic interpretation, potentially supplied by an agent.
- **Approval:** permission to apply an operation.
- **Rendering:** deterministic local application of the approved operation.

An agent's semantic guess must not silently override geometry or protection constraints. Agent classifications are stored as proposals with provenance. Approval follows an explicit, recorded approval policy; paint operations on unapproved regions fail unless the policy allows them (D-024, direction approved).

### 5.4 Mask and protection system

- Each paintable region has a mask.
- Protected linework and objects are represented separately from paint masks.
- Support boundary safety margins and edge-aware compositing.
- Allow masks to be reviewed, corrected, split, merged, and excluded.
- Keep original source pixels available for final compositing.
- Avoid destructive edits to the original document.

### 5.5 Materials and painting

Initial operations:
- Solid color fill.
- Texture/material fill.
- Opacity and tint.
- Scale and rotation.
- Blend mode from a documented, limited set.
- Clipping to a region mask.
- Optional lighting/detail preservation.

Materials should be data-driven and versioned. A material definition references texture assets and parameters; it should not embed large texture binaries in project metadata.

Texture sources (D-028): images the user provides and images an agent finds on the internet. The engine itself never downloads; agent-found files are imported like user files. Every imported texture is copied into the project and records its provenance and, when known, its license.

Pattern settings (D-028), comparable to an image editor's pattern overlay: angle, scale as a percentage of the physical tile size, offset, alignment anchor (page, region or a chosen point), opacity, tint, blend mode and seed. They are stored with each paint operation, so a fill can be adjusted and replayed.

Material scale is expressed in real-world units (for example, one texture tile represents 1.2 m × 0.2 m). Each page, or each viewport on a page, carries a drawing scale (for example 1:100) together with its source: declared, detected, calibrated from a dimension, or manual (D-023).

### 5.6 Layers and composition

The rendering model should support logical layers such as:
- Original drawing.
- Protected linework.
- Protected objects/text.
- Solid color overlays.
- Material/texture overlays.
- Optional annotations.

Layer order and visibility should be deterministic. The initial engine may implement a smaller subset, but the data model should not make future layers impossible.

Implemented subset (task 3.8): the drawing, solid colour, material and annotation layers, each shown or hidden at composition. Paints keep their history order across layers (the last visible paint covering a pixel wins); annotations number each visible paint and come with a legend. Ink is never painted, which stands in for the protected-linework layer for now.

### 5.7 History and reversibility

- Operations should be recorded as structured commands.
- Each operation should have inputs, target region IDs, parameters, timestamp/version metadata, and result status.
- Undo/redo should be supported in the core application model.
- Replaying the same project and operation sequence with the same engine/material versions should produce reproducible results within documented tolerances.
- Timestamps are metadata: they are excluded from content hashes and from replay comparisons.

### 5.8 Export

- Export raster output (PNG initially; TIFF may follow).
- Export PDF with paint overlays aligned to the original page.
- Preserve original vector/text content where feasible.
- Clearly report when an export path rasterizes content.
- Validate output dimensions, alignment, page count, and successful reopening.

## 6. Quality requirements

Quality is the primary optimization objective. The engine must prioritize:
1. Correct region boundaries.
2. No unintended spill into adjacent areas.
3. Preservation of original linework and annotations.
4. Texture alignment and natural appearance.
5. Export fidelity and coordinate accuracy.
6. Reproducibility and reversible edits.

Performance matters, but should be optimized after correctness is measurable.

## 7. Non-functional requirements

- Local operation without mandatory network access.
- Clear module boundaries and documented public interfaces.
- Structured logging and actionable error messages.
- Bounded memory use for large pages; avoid unnecessary full-resolution copies.
- Cancellation support for long-running jobs.
- Atomic writes for project metadata and exports where practical.
- Cross-platform design where dependencies permit; exact supported OS matrix remains an open decision.
- No provider-specific AI API inside the core.

## 8. Proposed initial technology direction

These are proposals to validate, not immutable requirements, unless `DECISIONS.md` marks them accepted:
- Language: Rust (D-007, accepted).
- Workspace: Cargo workspace.
- PDF rendering: PDFium via a maintained Rust binding, subject to licensing/distribution review (D-013).
- Image processing: Rust-native by default; OpenCV only as an optional, feature-gated adapter after measured need (D-014, accepted).
- Linked dependencies: no copyleft licenses until the project license is chosen (D-016, accepted).
- Parallelism: Rayon where deterministic behavior and memory use are controlled.
- Serialization: Serde.
- MCP: Rust MCP SDK (`rmcp` or a maintained compatible implementation), isolated in an adapter crate.
- CLI: a conventional Rust CLI framework.
- Future desktop GUI: undecided; Tauri + React and egui are candidates.
- Future plugin sandbox: WASM is a candidate, not an MVP requirement.

## 9. MVP acceptance criteria

The MVP is accepted only when it can:
1. Open the agreed-upon test PDF fixture.
2. Render a page at a configured resolution.
3. Detect candidate regions and produce inspectable IDs/masks.
4. Apply a solid color to a selected region.
5. Demonstrate that adjacent regions are not unintentionally changed in the test fixture.
6. Preserve protected linework to the agreed visual threshold.
7. Export a PNG and an aligned PDF overlay.
8. Reopen and validate the exported files.
9. Run automated tests for the core pipeline.
10. Work without an AI provider or network connection.

The initial user-supplied PDF may be used as a development fixture only if its redistribution rights are confirmed. Otherwise, keep it local and create synthetic or licensed fixtures for the public test suite.

## 10. Open questions

See `DECISIONS.md`. In particular, resolve license, platform support, GUI direction, PDFium distribution strategy, coordinate conventions, and test-fixture licensing before public release.
