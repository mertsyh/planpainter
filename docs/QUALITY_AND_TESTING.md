# Quality, Validation, and Testing

Quality is the primary product priority. A visually plausible output is not sufficient if the wrong region was painted.

## 1. Test layers

### Unit tests
- Geometry and coordinate conversions.
- Mask operations.
- Material parameter validation.
- Blend calculations.
- Operation history.
- Schema parsing and migrations.

### Integration tests
- PDF import and render.
- Region detection pipeline.
- Paint operation and compositing.
- Export and reopen validation.
- CLI and MCP request validation.

### Visual regression tests
Use fixed fixtures and compare outputs with documented tolerances. Store expected masks and reference renders only when licensing permits.

### Property and fuzz tests
- Invalid or extreme PDF metadata.
- Malformed project JSON.
- Empty, huge, or inconsistent masks.
- Invalid region IDs.
- Path traversal attempts.
- Unexpected MCP payloads.

## 2. Quality metrics

Track at least:
- Region detection precision and recall against labeled fixtures.
- Mask intersection-over-union (IoU).
- Boundary displacement / boundary F-score.
- Spill pixels outside approved masks.
- Protected-line preservation.
- Text/annotation preservation.
- Export alignment error.
- Reproducibility across repeated runs.

Do not publish arbitrary percentage targets until a representative, labeled evaluation set exists. Define thresholds from baseline measurements and product requirements.

## 3. Safety behavior

- Low-confidence regions must be marked for review.
- Ambiguous or open boundaries must not be silently auto-filled.
- Painting should be previewable before final export.
- Protected regions must override paint operations.
- The engine should report when it cannot reliably preserve a PDF feature.

## 4. Test fixtures

Create synthetic fixtures with known geometry:
- Rectangular rooms.
- Irregular polygons.
- Narrow corridors.
- Small gaps in walls.
- Thin linework.
- Furniture symbols.
- Text and dimension strings.
- Adjacent regions with shared boundaries.
- Rotated pages and non-default crop boxes.

Add real-world fixtures only when redistribution rights are clear. User-provided plans should remain private unless explicit permission is granted.

## 5. Performance and memory

Measure rather than guess:
- Render time per page and DPI.
- Peak resident memory.
- Region detection time.
- Texture composition time.
- Export time.
- Cache size.

Correctness and stable memory behavior come before aggressive optimization.
