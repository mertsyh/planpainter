# ADR 0003: Project, region, and history model

- Status: Proposed
- Date: 2026-12-16
- Decision owners: maintainer
- Decision: D-019. Drafted by Codex CLI (read-only), reviewed by Claude.

## Context

D-019 must define region identity, persistence and reversible editing before Phase 1 schema work. Re-analysis can change region boundaries and IDs, invalidating earlier paint operations.

Spike 0.7 split a hatched bathroom into 30 fragments and found approximately 1,200 cells on an unlabelled real architectural section. Door openings also joined adjacent rooms. The model must support both fragmentation and leakage corrections.

Spike 0.4 found different pixel coverage in eight of nine comparable whole-page and tiled rendering cases. Render configuration therefore affects analysis identity.

## Options

1. Mutable region records, full-page masks per region and inverse commands for undo. Simple initially, expensive to decode and difficult to replay after re-analysis.
2. Complete project snapshots after every edit. Straightforward restoration with substantial storage duplication.
3. Immutable analysis revisions, shared label maps, content-addressed assets and an append-only operation log. Requires explicit migration and history management.

## Decision

Select option 3.

**Project storage.** Use a relocatable, versioned directory.

| Path | Responsibility |
|---|---|
| `project.json` | Manifest, project revision, active analysis references and history head |
| `source/` | Immutable managed source copy with SHA-256 |
| `history.jsonl` | Append-only operation records |
| `assets/` | Immutable, SHA-256-addressed analysis, geometry, mask, material and texture assets |
| `cache/` | Deletable render tiles, previews, snapshots and reproducible derived data |
| `exports/` | Generated deliverables |

**Analysis and regions.** Each analysis creates an immutable, project-unique revision recording its page, source hash, transforms, profiles, algorithm versions and evidence. Every region reference is `(analysis_revision, region_id)`.

Store one lossless label map per page and analysis revision, tiled when necessary. Use bounding-box crop masks for edited or derived regions and canonical page-space vector outlines with holes. Preserve authoritative geometry and masks required for replay. Cache a label map only when its exact reconstruction is guaranteed.

Record containment as parent-child relationships. Paint operations specify whether to include enclosed children, exclude them or include an explicit selection. Protection takes precedence.

Make `merge_cells` a first-class operation that creates a derived region retaining its constituent references. Record splits, mask corrections and exclusions similarly. Barrier operations add or remove page-space virtual walls before segmentation. Automatically proposed barriers require approval.

**History and migration.** Operations record their ID, parent, registered type, inputs, targets, parameters, actor, versions, result status and timestamp. Classifications retain proposal provenance. Approvals and paints are separate operations governed by D-024.

Derive state by replaying the active ancestry. Undo and redo move the head pointer. Editing after undo creates a new branch while preserving existing records.

On re-analysis, compare old and new regions by intersection-over-union in a common coordinate frame. Record migration mappings explicitly. Carry forward unambiguous high-overlap matches subject to approval policy. Flag splits, merges, unmatched or ambiguous targets `needs_review` and withhold affected paint until resolved.

Write immutable assets and durable log records before atomically replacing the manifest. Use a single-writer lock and monotonically increasing project revision with `expected_revision` checks.

**Render identity.** Cache keys include source hash, page, renderer build and binding version, effective boxes, rotation, independently read UserUnit, DPI, canvas dimensions, matrix, background, flags, optional-content state, pixel format and whole/tiled mode, including grid origin, core dimensions and halo. Analysis keys additionally include algorithm versions, parameters and effective barriers.

Version persisted schemas, preserve namespaced `extensions`, and reject unknown core fields and unsupported future versions. Exclude timestamps from content hashes and replay comparisons.

## Consequences

Historical operations retain valid targets. Shared maps bound mask storage costs and support constant-time cell lookup. Immutable assets simplify recovery but require reachability-based garbage collection.

Phase 1 must replace the illustrative `FILE_FORMATS.md` layout and test replay, branching, interrupted commits, migration and cache deletion.

**Open questions.** Determine overlap thresholds and approval carry-forward rules, label-map and crop-mask encodings, outline simplification tolerances, redo branch selection, snapshot frequency and asset retention policy.
