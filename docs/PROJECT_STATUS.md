# Project Status

**Current stage:** Vision follow-ups and 4.12 complete; next: Phase 5  
**Current phase:** Phase 2 complete (tasks 2.1–2.12, 2026-12-17)  
**Implementation status:** Production workspace skeleton exists (ADR 0005 crates, xtask dependency check, Windows CI); typed geometry in `planpaint-domain`; PDFium adapter with a single worker thread (`planpaint-pdf-pdfium`); project format v1 (`planpaint-store-fs`). Dev-only fixture generator (`crates/planpaint-testkit`) and three throwaway spikes (`spikes/pdfium-render`, `spikes/coordinates`, `spikes/vision`) exist.

## Current focus

1. Maintainer review of ADRs 0001–0005 (`docs/adr/`) and of `docs/PHASE0_REPORT.md`.
2. Phase 1 exit: CLI opens, renders and exports repeatably (met). D-013 still needs path-coordinate verification before it can be accepted (the PDFium vector/text extraction port is not built yet).
3. Task 1.10 done: light CAD ink likely breaks the 50% threshold on real plans (`spikes/pdfium-render/LAYERS_RESULTS.md`); labelled truth for one real plan is the next evidence gap.

## Latest handoff

- Current branch: `main` on the private GitHub repository `mertsyh/planpainter`.
- Last completed task: 0.7 — vision spike (`spikes/vision/RESULTS.md`); 0.6 — export spike (`spikes/pdfium-render/EXPORT_RESULTS.md`); before it 0.5 (`spikes/coordinates/RESULTS.md`) and 0.4 (`spikes/pdfium-render/RESULTS.md`).
- Files changed (0.5): `Cargo.toml`, `Cargo.lock`, `spikes/coordinates/**`, `spikes/pdfium-render/{Cargo.toml,src/main.rs,src/geometry_check.rs}`, `docs/TASKS.md`, `docs/PROJECT_STATUS.md`.
- Tests run: `cargo fmt --all` OK; `cargo clippy -p spike-pdfium-render --all-targets -- -D warnings` OK; `cargo test` 21 passed. Spike: all fixtures render correctly in matrix mode; benchmark 57 samples.
- How to run the spike: download PDFium `chromium/8179` (see RESULTS.md, verify SHA-256) to `%LOCALAPPDATA%\planpaint-dev\pdfium\chromium-8179\` or set `PLANPAINT_PDFIUM_DLL`; then `cargo build -p spike-pdfium-render --release` and run `target/release/spike-pdfium-render <fixtures|tiles|extract|bench>`. The spike needs Rust ≥ 1.88 (lopdf → weezl).
- Known issues: PDFium ignores `/UserUnit` (engine must read it); tiled ≠ whole-page output by rare 1 px edge flips (tile grid belongs in the render profile); A0 at 600 dpi requires tiling; hidden OCG content is still extracted. Spike evidence is synthetic only — real-plan check (CX-01) still open.
- Independent review: `docs/CODEX_PDFIUM_REVIEW.md` (CX-01..CX-12) was the input plan; the Codex review of the 0.4 results is integrated.
- Stage 2C (2.5–2.6) is complete and reviewed; all 8 Codex findings are fixed (TASKS.md, "2C review fixes"). Task 2.7 (vector and text evidence, D-013 path-coordinate check) is complete. Task 2.8 (region features, states and gap proposals) is complete. Stage 2D (2.7–2.8) is complete and reviewed; 4 of 5 Codex findings are fixed, and native PDFium resource exhaustion is recorded in ADR 0004 (subprocess isolation before public beta). Stage 2E: 2.9 (previews), 2.10 (CLI `analyze`/`regions`) and 2.12 (thin MCP slice, ADR 0006) are complete and reviewed (`docs/CODEX_2E_REVIEW.md`); 6 of 8 Codex findings and the new one from the fix check are fixed; 2 are partial (link swaps during a tool call, segmentation buffers before the component cap; backlog before public beta). Task 2.11 (one real plan with maintainer-labelled rooms, private files in `testpdfs/`) is complete: mean IoU 0.93, no merges or missing rooms; stairs and door swings fragment rooms. **Phase 2 is complete.** Phase 3 tasks are in TASKS.md. Task 3.1 (operation log, undo/redo, single-writer lock) is complete. Task 3.2 (solid paint, effective paint area, D-024 approval policy) is complete. Task 3.3 (Multiply composition, painted PNG) is complete. Stage 3A is reviewed (`docs/CODEX_3A_REVIEW.md`: 4 of 6 High fixed, 2 declined in D-024). Task 3.4 (drawing scale per page) is complete. Task 3.5 (materials, texture import) is complete. Task 3.6 (texture fill with pattern settings) is complete. Task 3.7 (bundled catalog) was dropped by the maintainer: textures come from the user or agents (D-028 amended). Stage 3B is reviewed (`docs/CODEX_3B_REVIEW.md`, 5 High fixed). Task 3.8 (layers with visibility, numbered annotations and legend, PNG/TIFF export) is complete. Task 3.9 (PDF overlay export with reopen and per-class alignment check; vector solids, clipped texture images) is complete. Codex review of 3.8–3.9 (`docs/CODEX_3C_REVIEW.md`): 1 Critical and 6 High, all fixed. Task 3.10 (truth-free quality report, truth-based fixture goldens) is complete. Task 3.11 (CLI `paint`, `undo`, `redo`, `history`, `export`, plus `scale` and `material`) is complete. **Phase 3 is complete** and reviewed (`docs/CODEX_3D_REVIEW.md`, 5 High fixed). Phase 4 tasks are in TASKS.md (4.1–4.6); the room-splitting fixes from 2.11 are scheduled after Phase 4 (V.1, V.2). Task 4.1 (MCP painting tools) is complete. Task 4.2 (batch paints) is complete. Task 4.3 (agent textures from the project inbox) is complete. Task 4.4 (protect by region id) is complete. Task 4.5 (docs/CLI.md, docs/MCP.md) is complete. Stage 4A is reviewed (`docs/CODEX_4A_REVIEW.md`, 6 of 8 High fixed, 2 backlog before public beta). Task 4.6 (scripted agent workflow) is complete. **Phase 4 is complete.** Stage 4C (2026-12-18, after a real agent run on `ezgi-cati.pdf`): D-024 amended — the agent decides and may paint any region; `get_detail_view`, `min_area_pt2`, `undo`/`redo` `count`, revisions on material and scale writes; exports never carry labels and agents add no text (tasks 4.7–4.9). Tasks V.1 and V.2 (2026-12-20) are complete: door swings and stair treads are merged into their rooms (`segment/2`; on `ezgi-cati` mean IoU 0.931 -> 0.993, fragments 37 -> 1) and gap proposals must meet the walls square (`confidence/2`; the false barrier in region 17 is gone). Codex review in `docs/CODEX_V1_REVIEW.md`. Task 4.12 (2026-12-20) is complete: hatched cut walls and columns are paintable ink regions (`segment/3`, `confidence/3`, state `ink`). Next: Phase 5. Try it: `planpaint create <dir> <file.pdf>`, `planpaint analyze <dir>`, `planpaint paint <dir> --region ID --color #E0B080`, `planpaint export <dir> --format pdf`. Summary of Phase 0: `docs/PHASE0_REPORT.md`. Private test PDFs live in `testpdfs/` (git-ignored); currently a section (`kesit.pdf`) and a roof-terrace floor plan plotted from AutoCAD (`ezgi-cati.pdf`).
- Review workflow: Claude runs Codex CLI itself in read-only mode for risky tasks and phase ends; short Critical/High-only reviews saved under `docs/`.
- Independent review of results: `docs/CODEX_0.4_RESULTS_REVIEW.md` (F01–F10); corrections summarised at the top of RESULTS.md; benchmark mode bug (F02) fixed.
- Decisions requiring maintainer input: review of ADRs 0001–0005; D-013 stays PROPOSED (needs F01 binding fix, path-coordinate checks, real floor plan); D-017 to D-021, D-024, D-026 direction-approved and awaiting remaining Phase 0 evidence.

## Handoff note template

Update this file when switching contributors or coding agents:

- Current branch:
- Last completed task:
- Files changed:
- Tests run:
- Known issues:
- Next recommended task:
- Decisions requiring maintainer input:
