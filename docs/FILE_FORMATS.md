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

`source.kind` is `bundled`, `user` or `agent` (D-028). The parameters are the pattern settings; a paint operation may override them per region.

As stored since task 3.5, a material is the `parameters` of a `define_material` history record (no targets):

```json
{"material_id":"light-oak","category":"wood","texture_sha256":"<64 hex>","texture_px":[512,128],"tile_size_m":[1.2,0.2],"source":{"kind":"agent","origin_url":"https://example.com/oak.png","license":"unknown"},"defaults":{"scale_percent":100.0,"rotation_degrees":0.0,"offset_m":[0.0,0.0],"anchor":"page","opacity":1.0,"blend_mode":"multiply","seed":0}}
```

- The texture is `assets/<texture_sha256>.png`: the imported PNG or JPEG normalized to 8-bit RGB without metadata.
- `anchor` is `"page"`, `"region"` or `{"point": [x, y]}` (canonical page points); `blend_mode` is `multiply` or `normal`; `tint` (`#RRGGBB`) and `origin_url` are optional. Since task Q3 the settings may also hold `tone` (`#RRGGBB`: the texture's mean colour is moved to it at composition, keeping its variation) and `grain: true` (the texture's width axis follows the long axis of the painted area); both are written only when set, so older records read unchanged.
- Ids and categories are 1 to 64 of `a-z`, `0-9`, `-`. Tile sides are 1 mm to 1 km; scale 1 % to 10 000 %; rotation within ±360°.

## 6. Operation history example

`history.jsonl` holds one operation per line (task 3.1, ADR 0003). The manifest's `history_head` names the current operation; `project_revision` increases with every history write.

```json
{"v":1,"id":"op-000002","parent":"op-000001","type":"paint_solid","actor":"agent","engine":"planpaint/0.1.0","time_unix_ms":1797465600000,"targets":[{"analysis_revision":1,"region":3}],"parameters":{"color":"#D8C2A3","opacity":0.35,"children":{"select":[4,9]}}}
```

- `id` is the 1-based line number (`op-` and at least six digits); `parent` precedes it. Only succeeded operations are written.
- `type` is a registered type; an unknown type, field or line version is refused, never guessed at. Types so far: `paint_solid` (`children` is `"include"`, `"exclude"` or `{"select": [ids]}`) `approve_regions` (the user approves regions for agent paints, D-024; `parameters` is `{}`) `paint_material` (`parameters` is `{"material": "light-oak", "children": "include", "settings": {…}}` with the pattern settings as in §5 `defaults`), and `set_scale` (no targets; `parameters` is `{"page": 0, "source": "declared", "denominator": 50.0}` with source `declared`, `detected` or `manual`, or `{"page": 0, "source": "calibrated", "from": [x, y], "to": [x, y], "length_m": 3.0}` in canonical page points), `define_material` (§5), and `protect` / `unprotect` (task 4.4; `parameters` is `{"children": …}`; protected pixels are never painted, by earlier or later paints; only a user records `unprotect`). The targets of one operation belong to one analysis.
- `time_unix_ms` is informational and excluded from replay comparisons.
- Undo moves the head to the parent; redo moves it to the newest child of the head. Editing after an undo starts a new branch; no record is removed.
- Writers hold `project.lock` (created exclusively, removed when done) and may pass `expected_revision`; a mismatch is a conflict. A lock left by a crashed process must be removed by hand.
- An unterminated last line (a crash mid-append) is ignored and cut before the next append.
- A batch (task 4.2) is several consecutive operations, each the parent of the next, written in one append and published with one revision.

## 7. Migrations

- Increment schema versions for incompatible changes.
- Provide migration code and fixtures.
- Preserve a backup before migration.
- Reject unknown future schema versions safely.
- Document whether migrations are lossless.
