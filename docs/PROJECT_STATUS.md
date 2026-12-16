# Project Status

**Current stage:** Architecture validation  
**Current phase:** Phase 0 (tasks 0.1–0.3 done)  
**Implementation status:** No engine code yet. Dev-only fixture generator (`crates/planpaint-testkit`) exists.

## Current focus

1. Task 0.4 — PDFium spike. First step: render every testkit fixture and compare with its ground truth.
2. Tasks 0.5–0.7 — coordinate, export, and vision spikes.
3. Write ADRs for D-017 to D-021 from spike evidence.
4. Only then begin Phase 1 implementation.

## Latest handoff

- Current branch: `main`, pushed to the private GitHub repository `mertsyh/planpainter` (initial commit `db53c73`).
- Last completed task: 0.3 — Cargo workspace skeleton and synthetic fixture generator (see the task log in `docs/TASKS.md`).
- Files changed: `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `crates/planpaint-testkit/**`, `spikes/README.md`, `docs/TASKS.md`, `docs/PROJECT_STATUS.md`.
- Tests run: `cargo fmt --all --check` OK; `cargo clippy --all-targets -- -D warnings` OK; `cargo test` 21 passed, 0 failed.
- How to regenerate fixtures: `cargo run --bin planpaint-fixtures [OUT_DIR] [--dpi 72,150]` (default `target/fixtures`).
- Known issues: generated PDFs have not been rendered yet (no renderer installed); the clockwise `/Rotate` assumption is unverified until 0.4. Toolchain: rustc/cargo 1.100.1 (MSVC, VS 2022 build tools). In shells opened before the install, use `~/.cargo/bin/cargo` until the shell is restarted.
- Independent review: `docs/CODEX_PDFIUM_REVIEW.md` (Codex CLI, 12 findings CX-01..CX-12) reviewed Task 0.4 before it started. Its plan is the input for 0.4.
- Next recommended task: 0.4 — PDFium spike (needs decisions on the PDFium binary source and on reading /UserUnit; see D-013 and CX-05).
- Decisions requiring maintainer input: D-010 (license), D-012 (platform matrix), source of PDFium binaries for the spike; D-013, D-017 to D-021, D-024, D-026 are direction-approved and await Phase 0 evidence.

## Handoff note template

Update this file when switching contributors or coding agents:

- Current branch:
- Last completed task:
- Files changed:
- Tests run:
- Known issues:
- Next recommended task:
- Decisions requiring maintainer input:
