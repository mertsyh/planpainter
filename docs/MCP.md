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
- Writes are recorded as the agent. An agent may paint candidate regions and regions the user approved (by approving or painting them); `merged` and `fragment` regions need the user's approval (D-024), which no tool grants. An agent may protect regions but not lift protection, and `undo`/`redo` move only across operations an agent recorded.
- `export` never replaces a file.

## Tools

| Tool | Arguments (`*` required) | Result |
|---|---|---|
| `list_projects` | — | `projects[]` (`project`, `name`, `revision`), `truncated` |
| `inspect_project` | `project*` | pages (1-based) with size in points, rotation, UserUnit |
| `analyze_page` | `project*`, `page`, `dpi` (≤ 600), `barriers` (lines `[x0,y0,x1,y1]`) | analysis header, counts, `proposals` (approve one by passing its barrier back) |
| `list_regions` | `project*`, `revision`, `states`, `offset`, `limit` (≤ 500) | paged regions: `id`, `state`, `parent`, `area_pt2`, `bbox_pt`, `anchor_pt`, `words` |
| `get_overview` | `project*`, `revision` | annotated image (≤ 1600 px) |
| `get_region_preview` | `project*`, `region*`, `revision` | one region highlighted (≤ 512 px) |
| `paint_solid` | `project*`, `regions*`, `color*` (`#RRGGBB`), `opacity`, `children`, `analysis_revision`, `expected_revision` | `op`, `revision`, `analysis_revision`, `pixels`, `area_pt2` |
| `paint_material` | `project*`, `regions*`, `material*`, `opacity`, `rotation_degrees`, `scale_percent`, `blend` (`multiply`/`normal`), `children`, `analysis_revision`, `expected_revision` | as `paint_solid` |
| `paint_batch` | `project*`, `paints*` (1–100 items: `paint_solid`/`paint_material` arguments plus `type` `solid`/`material`, without `project`/`expected_revision`), `expected_revision` | `revision`, `paints[]`; all or nothing, errors name the item |
| `protect` | `project*`, `regions*`, `children`, `analysis_revision`, `expected_revision` | as `paint_solid` |
| `undo` / `redo` | `project*`, `expected_revision` | `head`, `revision` |
| `get_history` | `project*` | `revision`, `head`, `can_undo`, `redo`, `operations[]` |
| `list_materials` | `project*` | `materials[]` with tile size, provenance and default pattern settings |
| `get_scale` | `project*`, `page` | `scale` or null |
| `set_scale` | `project*`, `page`, `ratio` with `source` (`detected`/`manual`) or `calibration` `{from, to, length_m}`, `expected_revision` | the scale |
| `get_painted_preview` | `project*`, `page`, `layers` | painted image (≤ 1600 px, numbered by default), `legend`, `quality` |
| `export` | `project*`, `stem*`, `format` (`png`/`tiff`/`pdf`), `page`, `dpi` (≤ 600), `layers` | `path` (`exports/…`), legend and quality, or the PDF check |
| `list_inbox` | `project*` | `files[]` (`file`, `bytes`) in `inbox/` |
| `define_material` | `project*`, `file*`, `id*`, `tile_size_m*` (`[w, h]` metres), `category`, `origin_url`, `license`, `expected_revision` | the material, source `agent` |

`children`: `"include"` (default), `"exclude"`, or an array of enclosed region ids. `layers`: any of `drawing`, `solid`, `material`, `annotations`.

## Errors

A failed tool call has `isError: true` and `structuredContent.error = {kind, message}`. Kinds:

| Kind | Meaning | What the agent should do |
|---|---|---|
| `input` | bad arguments, unknown project, page or region, missing scale or material | fix the call |
| `approval` | the regions need the user's approval, or lifting protection | ask the user |
| `conflict` | `expected_revision` is stale, or an export file exists | re-read `get_history`, or choose another stem |
| `project` | the project is damaged or contains links | report to the user |
| `pdf`, `engine`, `io` | rendering or system failure | report to the user |

Protocol errors (unknown tool or method, parse errors, batches) are JSON-RPC errors.

## A sample session

1. `list_projects` → `inspect_project`.
2. `analyze_page` → `get_overview` and `list_regions`; check unclear regions with `get_region_preview`.
3. Read the scale from the page text, or ask the user; `set_scale` with `source: "detected"` or `"manual"`.
4. Optional: save a texture into `inbox/`, `list_inbox`, `define_material` with its origin URL and license.
5. `protect` areas the user wants untouched; `paint_batch` the rooms with `expected_revision`.
6. `get_painted_preview`: check `quality.safe`, `warnings` and `line_contrast`; `undo` and repaint lighter if lines lose contrast.
7. `export` (`pdf` for the plan with vector paint, `png` with `layers` including `annotations` for a numbered sheet).
