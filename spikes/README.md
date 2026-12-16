# Spikes (Phase 0)

Throwaway proof-of-concept code for Phase 0 tasks 0.4–0.7 (see `docs/TASKS.md`).

Rules:
- Spike code answers a question and is then deleted or rewritten. It is not engine code and must not be imported by engine crates.
- Each spike records its question, method, measurements, and conclusion in a short `RESULTS.md` next to it, and the conclusion goes into the relevant ADR.
- Spikes measure against generated fixtures from `crates/planpaint-testkit` (`cargo run --bin planpaint-fixtures`) and, where needed, private plans under `/private-fixtures/` (never committed).
- New dependencies in a spike still need a one-line justification in its `RESULTS.md`.
