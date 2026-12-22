# Codex review: G4 manual shapes (2026-12-22)

Read-only Codex review of ADR 0008 and the shape changes in the domain, store, raster and facade crates. 9 High findings, no Critical.

| # | Finding | Outcome |
|---|---|---|
| 1 | PDF export found pages only through region targets; shape-only pages lost their paint | Fixed: pages of live shape paints are exported (test: shape-only project) |
| 2 | The store's append accepted an agent moving or deleting a user's shape, and reused shape ids | Fixed: `History::check_shapes` under the writer lock (ids new, shapes exist and share a page, owners) |
| 3 | An agent could move or delete a protected (agent-made) shape and expose the protected area | Fixed: agents may not change protected shapes (store and facade) |
| 4 | Every shape of a paint held its own page-sized mask until the union | Fixed: `rings_mask` fills all rings into one buffer clipped to the page; rows limited to each ring |
| 5 | 4096-point polygons cost ~8 M edge pairs on every history load | Fixed: at most 1024 points (~0.5 M pairs) |
| 6 | A paint naming shapes of several z orders composed them all at the highest | Fixed: each z order composes at its own place (test) |
| 7 | Ink bleed after protection can tint protected ink beside a fill | Backlog: not shape-specific; pass the protection bits to `bleed_into_ink` |
| 8 | A near-square area's grain axis can differ between preview and export grids | Backlog: not shape-specific; derive a shape's axis from its geometry |
| 9 | The desktop overlay marks a whole shape protected after a partly overlapping unprotect | Backlog: screen only; draw protection from the replayed mask |
