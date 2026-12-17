# Codex review — stage 3A (tasks 3.1–3.3)

- Date: 2026-12-17. Codex CLI, `codex exec -s read-only`, static review of commits 425a072, 92b4da5 and 356a681. Critical/High only.
- Result: 6 High. 4 fixed, 2 declined with reasons (recorded in D-024).

| # | Finding | Disposition |
|---|---|---|
| 1 | An agent can paint enclosed, unapproved regions through the child policy (`include`, `select`) of an approved target. | **Declined.** Approval is per target. Enclosed regions lie inside the target's outer boundary, so painting them cannot spread past an approved room; covering furniture and symbols (often `fragment`) is the purpose of the child policy. Recorded in D-024. |
| 2 | A history line with `actor: agent` and `type: approve_regions` is accepted and grants approval. | **Fixed.** `Operation::check_actor`; `History::new` and `append` refuse agent approvals. Test: an agent approval is not written, and a hand-edited one makes the log invalid. |
| 3 | Replay does not re-check the approval policy, so a hand-edited log can hold an unauthorized agent paint. | **Declined.** The `actor` field is a record, not authentication: whoever can edit the log can equally write `actor: user`. The policy is enforced when an operation is recorded. Recorded in D-024. |
| 4 | Replay keeps every analysis and every mask (other pages too) before the render budget is checked; 100 large paints can need ~10 GB. | **Fixed.** Replay streams: analyses on other pages are never loaded, one analysis is held at a time, and `Engine::painted` marks each mask into a 4-byte index grid (checked against the budget) and drops it. `effective_paints` still returns every mask and says so. |
| 5 | An append can push `history.jsonl` past its 64 MiB read limit (or the manifest past 1 MiB), after which the project is unreadable. | **Fixed.** `append` refuses a record that would cross the limit; `write_manifest` refuses an oversized manifest. Test: a log filled to the limit refuses the next append and both files stay unchanged. |
| 6 | A `history.jsonl` link to another file can be truncated by tail recovery. | **Fixed.** `append` refuses a history that is a link or not a regular file before opening it. A swap between the check and the open is not caught (same limit as the 2E link checks; backlog). No test: file symlinks need Windows developer mode. |
