# Codex review — stage 3B (tasks 3.4–3.6)

- Date: 2026-12-17. Codex CLI, `codex exec -s read-only`, static review of the stage 3B files. Critical/High only. Task 3.7 (bundled catalog) was dropped by the maintainer before the review.
- Result: 5 High, all fixed.

| # | Finding | Fix |
|---|---|---|
| 1 | Composition trusted the texture size in the history record: a record saying 4 × 4 for a 5000 × 5000 asset bypassed the memory budget and gave the wrong tile period; extreme sizes could overflow the byte count. | `painted` reads each texture's size from its stored PNG header and refuses a record that disagrees; the budget is summed with checked arithmetic before any texture is decoded; a decoded texture must still have that size. Materials over 25 M pixels are invalid in the domain. Test: a hand-edited size makes composition fail. |
| 2 | Re-importing read an existing asset without a size limit, and a linked `assets/` could redirect writes. | `import_texture` refuses a linked `assets/` and an asset name that is not a regular file, and compares an existing asset only when its size equals the new bytes (bounded read). Tests: a directory in place of the asset and an `assets/` junction are refused; nothing is written outside. |
| 3 | Scale hints cloned a whole word per match: one huge word could ask for tens of GB. | At most one hint per word, 100 per page, word text cut to 64 characters. |
| 4 | Without an explicit revision, a material could be redefined between reading its defaults and appending the paint; composition read paints, materials, scale and the reported revision separately. | `paint_material` captures the revision before reading the material and appends at that revision. `painted` derives everything from one history snapshot and reports that snapshot's revision (`load_history_at`). |
| 5 | The reserved `bundled` source kind was still writable and loadable. | Refused on append and on load for every actor; the schema keeps the name. Test added. |
