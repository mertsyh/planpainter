# Project Status

**Current stage:** Architecture validation  
**Current phase:** Phase 0 (tasks 0.1–0.8 done)  
**Implementation status:** No engine code yet. Dev-only fixture generator (`crates/planpaint-testkit`) PDFium spike (`spikes/pdfium-render`) and coordinate spike (`spikes/coordinates`) exist.

## Current focus

1. Task 0.9 — ADRs for D-017 to D-021 and decisions D-010, D-012, D-013 (maintainer input needed).
2. Vector-evidence follow-up from 0.7 (TR-01) — needs a real floor-plan PDF.
3. Write ADRs for D-017 to D-021 from spike evidence.
4. Only then begin Phase 1 implementation.

## Latest handoff

- Current branch: `main` on the private GitHub repository `mertsyh/planpainter`.
- Last completed task: 0.7 — vision spike (`spikes/vision/RESULTS.md`); 0.6 — export spike (`spikes/pdfium-render/EXPORT_RESULTS.md`); before it 0.5 (`spikes/coordinates/RESULTS.md`) and 0.4 (`spikes/pdfium-render/RESULTS.md`).
- Files changed (0.5): `Cargo.toml`, `Cargo.lock`, `spikes/coordinates/**`, `spikes/pdfium-render/{Cargo.toml,src/main.rs,src/geometry_check.rs}`, `docs/TASKS.md`, `docs/PROJECT_STATUS.md`.
- Tests run: `cargo fmt --all` OK; `cargo clippy -p spike-pdfium-render --all-targets -- -D warnings` OK; `cargo test` 21 passed. Spike: all fixtures render correctly in matrix mode; benchmark 57 samples.
- How to run the spike: download PDFium `chromium/8179` (see RESULTS.md, verify SHA-256) to `%LOCALAPPDATA%\planpaint-dev\pdfium\chromium-8179\` or set `PLANPAINT_PDFIUM_DLL`; then `cargo build -p spike-pdfium-render --release` and run `target/release/spike-pdfium-render <fixtures|tiles|extract|bench>`. The spike needs Rust ≥ 1.88 (lopdf → weezl).
- Known issues: PDFium ignores `/UserUnit` (engine must read it); tiled ≠ whole-page output by rare 1 px edge flips (tile grid belongs in the render profile); A0 at 600 dpi requires tiling; hidden OCG content is still extracted. Spike evidence is synthetic only — real-plan check (CX-01) still open.
- Independent review: `docs/CODEX_PDFIUM_REVIEW.md` (CX-01..CX-12) was the input plan; the Codex review of the 0.4 results is integrated.
- Next recommended task: 0.9 — ADRs (`docs/QUALITY_METRICS.md` written in 0.8). Private test PDFs live in `testpdfs/` (git-ignored); currently one section drawing (`kesit.pdf`), a floor plan is still needed.
- Review workflow: Claude runs Codex CLI itself in read-only mode for risky tasks and phase ends; short Critical/High-only reviews saved under `docs/`.
- Independent review of results: `docs/CODEX_0.4_RESULTS_REVIEW.md` (F01–F10); corrections summarised at the top of RESULTS.md; benchmark mode bug (F02) fixed.
- Decisions requiring maintainer input: D-013 stays PROPOSED (needs F01 binding fix, path-coordinate checks, real CAD plans); D-010 (license), D-012 (platform matrix); D-017 to D-021, D-024, D-026 direction-approved and awaiting remaining Phase 0 evidence.

## Handoff note template

Update this file when switching contributors or coding agents:

- Current branch:
- Last completed task:
- Files changed:
- Tests run:
- Known issues:
- Next recommended task:
- Decisions requiring maintainer input:
