# AI-Assisted Development Workflow

This document is tool-agnostic. It applies to Codex, Claude Code, other coding agents, and human contributors.

## 1. Source of truth

This is the canonical reading list. Other files (`README.md`, `CONTRIBUTING.md`, `AGENTS.md`, `CLAUDE.md`) link here instead of keeping their own lists.

Read these files before making architectural or implementation changes:
1. `README.md`
2. `docs/PROJECT_STATUS.md` (current phase and last handoff)
3. `docs/PROJECT_SPEC.md`
4. `docs/ARCHITECTURE.md`
5. `docs/DECISIONS.md`
6. `docs/ROADMAP.md`
7. `docs/TASKS.md`
8. `docs/FILE_FORMATS.md`
9. `docs/QUALITY_AND_TESTING.md`
10. `docs/TECHNICAL_REVIEW.md` (open findings and their status)

This repository documentation is the source of truth, not a previous chat transcript or an agent's hidden memory.

## 2. Required working behavior

Before coding:
- Inspect the repository and current git status.
- Read the relevant documentation and existing code.
- Identify the current phase and task.
- State assumptions and any conflicts.
- Propose a small implementation plan.

During coding:
- Work only on the requested scope.
- Preserve module boundaries.
- Prefer small, reviewable changes.
- Add or update tests with implementation.
- Avoid unnecessary dependencies and abstractions.
- Do not add provider-specific AI logic to the core.
- Do not introduce GUI dependencies into engine crates.
- Do not silently change file formats or public APIs.

After coding:
- Run formatting, linting, unit tests, and relevant integration tests.
- Report exact commands and outcomes.
- Update `TASKS.md`, docs, and ADRs when appropriate.
- List limitations and follow-up work.
- Do not claim tests passed if they were not run.

## 3. Human approval gates

Ask for maintainer approval before:
- Changing an `ACCEPTED` architecture decision.
- Adding a substantial native dependency.
- Changing the project file format incompatibly.
- Adding network access or telemetry.
- Adding a cloud AI dependency.
- Introducing dynamic code/plugin loading.
- Changing licensing or redistributing third-party binaries.
- Deleting or rewriting user source documents.

## 4. Implementation discipline

- Prefer explicit types and typed errors.
- Keep coordinate spaces explicit.
- Avoid global mutable state.
- Make long-running jobs cancellable.
- Keep file writes atomic where practical.
- Validate all external inputs, especially MCP tool arguments and filesystem paths.
- Keep logs useful but avoid exposing sensitive document contents.
- Use deterministic seeds for any randomized texture placement.
- Document algorithm parameters and version them when they affect output.

## 5. Agent handoff

When handing work from one agent to another, update:
- `docs/TASKS.md`
- Relevant architecture decision records.
- A short handoff note containing current branch, changed files, tests, known issues, and next task.

Do not rely on one agent's conversation history being available to another.

## 6. Suggested task prompt

```text
Read README.md and the relevant files under docs/ before making changes.
Inspect the repository and git status.
Work only on: [specific task].
Follow docs/AI_WORKFLOW.md and the accepted decisions in docs/DECISIONS.md.
First provide a concise implementation plan and identify conflicts or assumptions.
Do not change accepted architecture decisions without approval.
Implement the task, add tests, run relevant checks, and update docs/TASKS.md.
Report changed files, commands run, test results, limitations, and next steps.
```

## 7. Optional vendor-specific adapters

The canonical instructions remain in this file. If a tool benefits from a special entry-point file, keep it short and make it point back here:
- Codex may use a small `AGENTS.md`.
- Claude Code may use a small `CLAUDE.md`.
- Other tools may use their own equivalent.

These files must not duplicate or contradict the canonical project documentation.
