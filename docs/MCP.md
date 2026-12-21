# PlanPaint MCP server

`planpaint-mcp` lets an MCP client (an AI agent) find rooms in plan PDFs and paint them, without touching pixels or files (task 4.5; ADR 0006). Contract: every result carries `"contract": "planpaint.v1"`.

## Setup

1. Build: `cargo build --release -p planpaint-mcp` → `target\release\planpaint-mcp.exe`.
2. Create projects with the CLI (`planpaint create <root>\<name> <file.pdf>`); the server cannot import PDFs.
3. Register the server with the root folder that holds the projects:

   Claude Code:
   ```powershell
   claude mcp add planpaint -- D:\planpainter\target\release\planpaint-mcp.exe --root D:\projects --pdfium "$env:LOCALAPPDATA\planpaint-dev\pdfium\chromium-8179\bin\pdfium.dll"
   ```
   Claude Desktop (`claude_desktop_config.json`):
   ```json
   {"mcpServers": {"planpaint": {
     "command": "D:\\planpainter\\target\\release\\planpaint-mcp.exe",
     "args": ["--root", "D:\\projects"],
     "env": {"PLANPAINT_PDFIUM_DLL": "C:\\Users\\<you>\\AppData\\Local\\planpaint-dev\\pdfium\\chromium-8179\\bin\\pdfium.dll"}}}}
   ```

Transport is stdio, newline-delimited JSON-RPC 2.0 (protocol versions `2025-06-18`, `2024-11-05`), at most 1 MiB per line; logs go to stderr.

## Scope and safety (ADR 0006)

- The server works only inside `--root`. Tools name projects by plain directory names directly under it; links inside a project are refused. Results never contain absolute paths.
- No tool takes a path. Textures come from the project's `inbox/` folder by plain file name: the agent finds a texture with its own tools and saves it there (the user may put files there too). The engine never downloads (D-028).
- Writes are recorded as the agent. The agent decides what each region is and may paint any region, whatever its state (D-024, amended 2026-12-18); region states are hints. Protected regions are never painted. An agent may protect regions but not lift protection, and `undo`/`redo` move only across operations an agent recorded.
- Deliverables are PlanPaint's exports only: agents never add text, titles, labels, legends, scale bars or extra sheets, and exports never carry labels (`export` refuses the `annotations` layer).
- `export` never replaces a file.

## Tools

| Tool | Arguments (`*` required) | Result |
|---|---|---|
| `list_projects` | — | `projects[]` (`project`, `name`, `revision`), `truncated` |
| `inspect_project` | `project*` | pages (1-based) with size in points, rotation, UserUnit |
| `analyze_page` | `project*`, `page`, `dpi` (≤ 600), `barriers` (lines `[x0,y0,x1,y1]`), `min_area_pt2` (4–10 000, default 20 since `segment/4`, so stools and stair treads are regions; ink regions keep at least 100) | analysis header, counts, `proposals` (approve one by passing its barrier back) |
| `list_regions` | `project*`, `revision`, `states` (candidate, fragment, merged, ink; default all), `kinds` (room, stair, furniture, strip, wall, symbol; default all), `offset`, `limit` (≤ 500) | paged regions: `id`, `state`, `kind`, `parent`, `area_pt2`, `bbox_pt`, `anchor_pt`, `words` |
| `get_overview` | `project*`, `revision` | annotated image (≤ 1600 px) |
| `get_region_preview` | `project*`, `region*`, `revision` | one region highlighted (≤ 512 px) |
| `get_detail_view` | `project*`, `bbox*` (`[x0,y0,x1,y1]` page points), `revision` | close-up (≤ 1600 px, up to 4× enlarged): every region in the box, children and fragments included, tinted with its id; `bbox` shown, `px_per_pt` |
| `paint_solid` | `project*`, `regions*`, `color*` (`#RRGGBB`), `opacity`, `children`, `analysis_revision`, `expected_revision` | `op`, `revision`, `analysis_revision`, `pixels`, `area_pt2` |
| `paint_material` | `project*`, `regions*`, `material*`, `opacity`, `rotation_degrees`, `scale_percent`, `blend` (`multiply`/`normal`), `tone` (`#RRGGBB`: the texture's mean colour moves to it, grain kept), `grain` (texture width along the area's long side), `children`, `analysis_revision`, `expected_revision` | as `paint_solid` |
| `paint_batch` | `project*`, `paints*` (1–100 items: `paint_solid`/`paint_material` arguments plus `type` `solid`/`material`, without `project`/`expected_revision`), `expected_revision` | `revision`, `paints[]`; all or nothing, errors name the item |
| `list_styles` | `project*` | `profiles[]` (`style-3` default, `style-2`): `surfaces[]` (`id`, `use_for`, `texture`, `tone`, `tile_m`, `opacity`, `grain`) and `kinds` (room → floor-room, stair → stair, wall → column) |
| `apply_style` | `project*`, `profile`, `kinds` (kind → surface or null), `regions` (`"id"` → surface or null; wins over the kind), `materials` (texture asset → material id; default the asset name in lower case), `dry_run`, `analysis_revision`, `expected_revision` | `profile`, `version`, `analysis_revision`, `revision`, `paints[]` (`surface`, `regions`, `material` or null for flat, `tone`, `op`, `pixels`), `missing[]` (textures painted flat), `unassigned` (region ids by kind); up to 500 paints in one write, regions inside a painted region keep their own surface, a grain surface is one paint per region |
| `check_delivery` | `project*`, `page` | `ok`, `unpainted[]` (`id`, `kind`, `area_pt2`, `painted`), `white_islands[]` (`bbox_pt`, `area_pt2`; at most 50, `white_islands_total`), `kinds[]` (fills per kind with their regions), `warnings[]` |
| `protect` | `project*`, `regions*`, `children`, `analysis_revision`, `expected_revision` | as `paint_solid` |
| `undo` / `redo` | `project*`, `count` (1–500, default 1; a batch's length reverses the whole batch), `expected_revision` | `head`, `revision`, `count` |
| `get_history` | `project*` | `revision`, `head`, `can_undo`, `redo`, `operations[]` |
| `list_materials` | `project*` | `materials[]` with tile size, provenance and default pattern settings |
| `get_scale` | `project*`, `page` | `scale` or null |
| `set_scale` | `project*`, `page`, `ratio` with `source` (`detected`/`manual`) or `calibration` `{from, to, length_m}`, `expected_revision` | the scale |
| `get_painted_preview` | `project*`, `page`, `layers` | painted image as exported (≤ 1600 px; add `annotations` to number the paints, for checking only), `legend`, `quality` |
| `export` | `project*`, `stem*`, `format` (`png`/`tiff`/`pdf`), `page` and `layers` (png/tiff only; no `annotations`), `dpi` (≤ 600; default: 300, lowered to fit the memory budget (about 260 for A1), never below the analysis resolution), `ink` (pdf only: `neutral` turns coloured CAD pens grey, default; `original` keeps them) | `path` (`exports/…`), legend and quality, or the PDF check |
| `list_inbox` | `project*` | `files[]` (`file`, `bytes`) in `inbox/` |
| `define_material` | `project*`, `file*`, `id*`, `tile_size_m*` (`[w, h]` metres), `category`, `origin_url`, `license`, `expected_revision` | the material, source `agent` |

`children`: `"include"` (default), `"exclude"`, or an array of enclosed region ids. `layers`: any of `drawing`, `solid`, `material`, `annotations`.

## Errors

A failed tool call has `isError: true` and `structuredContent.error = {kind, message}`. Kinds:

| Kind | Meaning | What the agent should do |
|---|---|---|
| `input` | bad arguments, unknown project, page or region, missing scale or material | fix the call |
| `approval` | lifting protection, or undoing the user's operations | ask the user |
| `cancelled` | a job cancelled by an interactive client (not used by this server) | retry |
| `conflict` | `expected_revision` is stale, or an export file exists | re-read `get_history`, or choose another stem |
| `project` | the project is damaged or contains links | report to the user |
| `pdf`, `engine`, `io` | rendering or system failure | report to the user |

Protocol errors (unknown tool or method, parse errors, batches) are JSON-RPC errors.

## A sample session

1. `list_projects` → `inspect_project`.
2. `analyze_page` → `get_overview`, then `get_detail_view` part by part to identify every region (rooms, stairs and their treads, door swings, furniture, fixtures); `list_regions` for areas and parents. If small shapes stay white and unnumbered, analyze again with a lower `min_area_pt2`; `check_delivery` lists them as white islands. Doorways whose door swing and leaf are drawn are closed along the wall line automatically (task Q5.2), so a swing belongs to the room it opens into; an opening without a drawn door still joins its rooms until you pass a barrier.
3. Read the scale from the page text, or ask the user; `set_scale` with `source: "detected"` or `"manual"`.
4. Optional: save a texture into `inbox/`, `list_inbox`, `define_material` with its origin URL and license.
5. `protect` areas the user wants untouched; `paint_batch` every surface with `expected_revision`, fragments of a space together; decide for each piece of furniture (`children`).
6. `get_painted_preview`: check `quality.safe`, `warnings` and `line_contrast`; `undo` and repaint lighter if lines lose contrast.
7. `export` (`pdf` for the plan with vector paint, or `png`/`tiff`). Deliver these files only.
