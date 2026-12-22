# ADR 0008: Manual shapes

- Status: Proposed (2026-12-22)
- Date: 2026-12-22
- Decision owners: maintainer
- See `docs/DESKTOP_GUI_PLAN.md` §6 and G4, ADR 0003 (history), D-024 (agents).

## Context

The segmenter cannot find everything: open passages, rooms drawn without closed lines, and areas the user wants painted differently from the region around them. The desktop app needs shapes that the user draws, records in the history and paints like regions.

## Decision

**Domain.** A `ManualShape` is a rectangle or a simple polygon in page points (ADR 0001) on one page:
- `id`: assigned by the engine, one more than the highest shape id anywhere in the history (undone operations included), so an id is never reused.
- `page`, `name` (may be empty, at most 80 characters), `z_order` (integer).
- `geometry`: `Rect { x0, y0, x1, y1 }` with `x0 < x1`, `y0 < y1`, or `Polygon { points }` with 3 to 1 024 finite points, no edge crossing another, and a non-zero area. Coordinates lie within ±100 000 pt.

**Operations** (additive types; old projects and old `history.jsonl` load unchanged):
- `create_shape` (the whole shape as parameters, no targets),
- `transform_shape` (id, new geometry, and optionally a new name or z order),
- `delete_shape` (id).

Replaying the active operations in order gives the current shapes. A transform or delete of a shape that does not exist at that point fails when it is recorded.

**Paint and protection targets.** `paint_solid`, `paint_material`, `protect` and `unprotect` gain an optional parameter `shapes: [id, ...]` (sorted, distinct). An operation names either regions (`targets`) or shapes, never both, so each resolves to one mask on one grid. A paint follows its shape's current geometry: moving a shape moves its paint, and a deleted shape's paints no longer show (undo brings them back).

**Rasterisation.** A shape becomes a pixel mask by the even-odd rule at pixel centres, on the grid of the image being made: the export or preview dpi for compositions, so its edges are as sharp as the output. The same Multiply and ink rules apply as for regions: ink stays on top and bleeds and pockets are handled after all paints.

**Order.** Region paints compose first, in history order; shape paints compose above them, by `z_order` and then history order. A paint naming shapes of several z orders composes each z order at its own place. Protection applies to every paint, regions and shapes alike.

**Agents.** An agent may create shapes and paint any shape. It may not transform or delete a shape a user created, nor a protected shape (the same rule as for undo, D-024 amendment). The store checks shape ids, existence, pages and owners under the writer lock, so no client can bypass it.

## Consequences

- Shapes need no analysis, so they survive reanalysis; region paints still name an analysis revision.
- An engine older than this ADR refuses a history that holds shape operations ("unknown operation type"), as ADR 0003 intends.
- The delivery check (Q4) counts a region as painted where shape paints cover it.
- Not yet: converting a region to a shape, holes in polygons, curves, and a vector clip for shapes in the PDF (they are written as raster like region paints).
