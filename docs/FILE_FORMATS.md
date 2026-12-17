# Project and Asset Formats

**Status:** proposal. The exact schemas must be validated and versioned before implementation. The project, region, and history model is being redesigned under D-019 (see `TECHNICAL_REVIEW.md` TR-16, TR-25, TR-26, TR-28): immutable analysis revisions, append-only history, content-addressed assets, one label map per page and revision instead of one full-page mask per region, and a deletable `cache/`. The layout and examples below will be replaced by that ADR; do not implement them as-is.

## 1. Principles

- Project metadata is human-inspectable.
- Large raster assets and masks are stored as separate files.
- Every persisted schema has a version.
- Internal Rust struct layout is not the public file-format contract.
- Paths are relative to the project root where possible.
- Imports never overwrite the original source without explicit user action.
- A project should be relocatable as a directory. Therefore the source document is a managed copy inside the project, recorded with its SHA-256 hash. A reference-only mode, if ever added, is explicitly non-relocatable.
- Every geometric value declares its coordinate space, either on the value or once on the object that contains it. No bare `[x, y]`.

## 2. Suggested project layout

```text
example-project/
├── project.json
├── source/
│   └── original.pdf
├── pages/
│   └── page-0001/
│       ├── render.png
│       ├── analysis.json
│       └── regions/
│           ├── region-0001.mask.png
│           └── region-0002.mask.png
├── materials/
├── layers/
├── history/
└── exports/
```

## 3. Project metadata example

```json
{
  "format": "planpaint-project",
  "schema_version": 1,
  "project_id": "project-example",
  "name": "Example plan",
  "source_document": "source/original.pdf",
  "pages": [
    {
      "page_id": "page-0001",
      "page_number": 1,
      "render_profile": {
        "dpi": 300,
        "color_space": "srgb"
      },
      "analysis_revision": 1
    }
  ]
}
```

## 4. Region metadata example

```json
{
  "region_id": "region-0001",
  "page_id": "page-0001",
  "analysis_revision": 1,
  "mask_path": "pages/page-0001/regions/region-0001.mask.png",
  "bounds": {
    "coordinate_space": "raster_px",
    "x": 100,
    "y": 200,
    "width": 450,
    "height": 300
  },
  "area_pixels": 82000,
  "centroid": { "coordinate_space": "raster_px", "x": 320.5, "y": 350.0 },
  "confidence": 0.91,
  "classification": "unknown",
  "review_state": "needs_review"
}
```

Examples are illustrative, not final schema contracts. Coordinate semantics, mask encoding, stable ID rules, and confidence calibration must be decided before release.

## 5. Material definition example

```json
{
  "material_id": "light-oak",
  "schema_version": 1,
  "category": "wood",
  "texture_asset": "textures/light-oak.png",
  "tile_size_m": [1.2, 0.2],
  "source": {
    "kind": "agent",
    "origin_url": "https://example.com/oak.png",
    "license": "unknown"
  },
  "parameters": {
    "scale_percent": 100.0,
    "rotation_degrees": 0.0,
    "offset_m": [0.0, 0.0],
    "anchor": "region",
    "opacity": 0.9,
    "blend_mode": "normal",
    "tint": "#D8C2A3",
    "seed": 42
  }
}
```

`source.kind` is `bundled`, `user` or `agent` (D-028). The parameters are the pattern settings; a paint operation may override them per region. The field names are a draft until the Phase 3 schema task.

## 6. Operation history example

```json
{
  "operation_id": "op-0001",
  "operation_type": "apply_material",
  "target_region_ids": ["region-0001"],
  "parameters": {
    "material_id": "light-oak"
  },
  "engine_version": "0.1.0",
  "status": "succeeded"
}
```

## 7. Migrations

- Increment schema versions for incompatible changes.
- Provide migration code and fixtures.
- Preserve a backup before migration.
- Reject unknown future schema versions safely.
- Document whether migrations are lossless.
