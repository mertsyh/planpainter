# Codex review: Q5.2–Q5.4 (2026-12-21)

Short read-only review (`codex exec -s read-only`) of the uncommitted changes for Q5.2 (doorway barriers from drawn door swings), Q5.3 (ring regions are strips) and Q5.4 (PDF export dpi step-down). Critical and High only.

| # | Finding | Outcome |
|---|---|---|
| 1 | Previews re-derived door barriers only for the current algorithm version, so a later version would drop them from `segment/5` previews. | Fixed: previews draw door barriers for `segment/5` and later; a version that changes them must keep this replay. Storing them in the analysis identity is not done (they are derived from the PDF and the version). |
| 2 | Each arc scanned every straight path: work unbounded on dense sheets. | Fixed: leaf candidates carry a box for quick rejection; at most 5 000 arcs per page. |
| 3 | A leaf drawn in the same path object as its arc was ignored (whole object `curved`). | Fixed: leaves are judged by shape (subpaths within 3 pt of a line), not by the `curved` flag; unit test. |
| 4 | A clipped or hidden door symbol can split a visibly open space; the cut is not checked against the jambs. | Backlog: require rendered support for the arc and leaf, and jamb contact. Documented as a limitation in `doors.rs`. |
| 5 | The overview still gave rooms inside a ring the ring's tint and id. | Fixed: a ring passes no cell down in `preview::cells`. |
| 6 | `prepare` can fail on the budget before the step-down retry. | Fixed: budget refusals from `prepare` are retried too. |
| 7 | Decoded textures held by `Prepared` are not charged against the overlay allowance. | Backlog (accounting predates Q5.4). |
| 8 | The step-down floor is the newest painted analysis's dpi; an older paint on a finer analysis can lose thin parts. | Backlog: use the highest dpi among active paint analyses. |
