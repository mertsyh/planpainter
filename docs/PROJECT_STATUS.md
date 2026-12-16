# Project Status

**Current stage:** Architecture validation  
**Current phase:** Phase 0 (tasks 0.1–0.4 done)  
**Implementation status:** No engine code yet. Dev-only fixture generator (`crates/planpaint-testkit`) and throwaway PDFium spike (`spikes/pdfium-render`) exist.

## Current focus

1. Task 0.5 — coordinate spike, building on the transform verified in 0.4.
2. Tasks 0.6–0.7 — export and vision spikes.
3. Write ADRs for D-017 to D-021 from spike evidence.
4. Only then begin Phase 1 implementation.

## Latest handoff

- Current branch: `main` on the private GitHub repository `mertsyh/planpainter`.
- Last completed task: 0.4 — PDFium spike (see `spikes/pdfium-render/RESULTS.md` and the task log in `docs/TASKS.md`).
- Files changed: `Cargo.toml` (spike member), `Cargo.lock`, `spikes/pdfium-render/**`, `docs/TASKS.md`, `docs/PROJECT_STATUS.md`.
- Tests run: `cargo fmt --all` OK; `cargo clippy -p spike-pdfium-render --all-targets -- -D warnings` OK; `cargo test` 21 passed. Spike: all fixtures render correctly in matrix mode; benchmark 57 samples.
- How to run the spike: download PDFium `chromium/8179` (see RESULTS.md, verify SHA-256) to `%LOCALAPPDATA%\planpaint-dev\pdfium\chromium-8179\` or set `PLANPAINT_PDFIUM_DLL`; then `cargo build -p spike-pdfium-render --release` and run `target/release/spike-pdfium-render <fixtures|tiles|extract|bench>`. The spike needs Rust ≥ 1.88 (lopdf → weezl).
- Known issues: PDFium ignores `/UserUnit` (engine must read it); tiled ≠ whole-page output by rare 1 px edge flips (tile grid belongs in the render profile); A0 at 600 dpi requires tiling; hidden OCG content is still extracted. Spike evidence is synthetic only — real-plan check (CX-01) still open.
- Independent review: `docs/CODEX_PDFIUM_REVIEW.md` (CX-01..CX-12) was the input plan; a Codex review of the 0.4 results is the next step.
- Next recommended task: 0.5 — coordinate spike.
- Decisions requiring maintainer input: D-013 (evidence now supports ACCEPTED for render/inspect/extract with the conditions in RESULTS.md); D-010 (license), D-012 (platform matrix); D-017 to D-021, D-024, D-026 direction-approved and awaiting remaining Phase 0 evidence.

## Handoff note template

Update this file when switching contributors or coding agents:

- Current branch:
- Last completed task:
- Files changed:
- Tests run:
- Known issues:
- Next recommended task:
- Decisions requiring maintainer input:
