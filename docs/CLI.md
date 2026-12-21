# `planpaint` command-line interface

Contract version: the JSON output below is stable within `planpaint.v1` (task 4.5). Fields may be added; existing fields keep their meaning.

## Setup (Windows)

1. Build: `cargo build --release -p planpaint-cli` → `target\release\planpaint.exe`.
2. PDFium: `%LOCALAPPDATA%\planpaint-dev\pdfium\chromium-8179\bin\pdfium.dll` (see `spikes/pdfium-render/RESULTS.md` for the build and its SHA-256). Point to it with `PLANPAINT_PDFIUM_DLL` or `--pdfium <path>` (an absolute path).
3. In PowerShell:
   ```powershell
   $env:PLANPAINT_PDFIUM_DLL = "$env:LOCALAPPDATA\planpaint-dev\pdfium\chromium-8179\bin\pdfium.dll"
   Set-Alias planpaint D:\planpainter\target\release\planpaint.exe
   ```
   Quote colours: `"#E0B080"` (`#` starts a comment in PowerShell).

## Conventions

- Pages are 1-based. Coordinates are canonical page points (origin top-left of the crop box, y down, rotation applied).
- Every command accepts `--json`: one JSON object on stdout. On failure: `{"error": {"kind", "message"}}`.
- Exit codes: `0` success, `1` failure (`kind` is `engine`, `pdf`, `project`, `input`, `io`, `conflict`, `approval` or `cancelled`, the last only for library clients that cancel a job), `2` usage error (`kind` `usage`).
- Writes take `--expect-revision R` and fail with `conflict` if the project is at another revision. The project revision is in `inspect`, `history` and every write's result.
- Files are written only under `<project>/exports/`; stems are letters, digits, `-`, `_`, `.`. An existing export with the same stem is replaced (the MCP server never replaces).
- `--budget-mib M` bounds memory for rendering and composition (default 1024); too small a budget is an `input` error and writes nothing.

## Workflow

```powershell
planpaint create D:\p\roof D:\plans\roof.pdf          # import (copies the PDF)
planpaint analyze D:\p\roof                           # regions + exports\analysis-1-overview.png
planpaint regions D:\p\roof --preview 17              # one region, highlighted
planpaint paint D:\p\roof --region 17 --color "#F0C8A0"
planpaint paint D:\p\roof --region 18,73 --color "#A0C8F0" --opacity 0.6
planpaint protect D:\p\roof --region 31               # e.g. the stair
planpaint history D:\p\roof
planpaint undo D:\p\roof ; planpaint redo D:\p\roof
planpaint export D:\p\roof --layers drawing,solid,material,annotations --out numbered
planpaint export D:\p\roof --format pdf
```

Materials need a drawing scale:

```powershell
planpaint scale D:\p\roof --ratio 50 --source declared
planpaint material D:\p\roof --id oak --texture D:\tex\oak.jpg --tile-m 0.6,0.6 --category wood --license CC0-1.0
planpaint paint D:\p\roof --region 17 --material oak --rotation 45 --scale-percent 120
```

## Commands

| Command | Writes | JSON result (main fields) |
|---|---|---|
| `create <dir> <file.pdf> [--name N]` | new project | `name`, `revision`, `source_sha256`, `source_bytes`, `original_name`, `pages[]` |
| `inspect <dir>` | — | as `create` |
| `render <dir> [--page] [--dpi] [--tile]` | render cache | `page`, `dpi`, `width`, `height` |
| `export-png <dir> [--page] [--dpi] [--tile] [--out]` | `exports/` | `path`, `page`, `dpi` |
| `analyze <dir> [--page] [--dpi] [--barrier X0,Y0,X1,Y1]... [--min-area A]` | analysis revision, overview PNG | analysis report: `revision`, `page`, `dpi`, `regions[]` (`id`, `state` candidate/fragment/merged/ink, `kind` room/stair/furniture/strip/wall/symbol, `parent`, `area_pt2`, `bbox_pt`, `anchor_pt`, `words`), `proposals[]` (`barrier`), `overview`. Drawn door swings with their leaf close their doorways along the wall line (task Q5.2); a hairline ring around the floor (an outer wall drawn as two lines) is a `strip`, so the spaces inside it stay rooms (Q5.3) |
| `regions <dir> [--revision R] [--preview ID]` | preview PNG with `--preview` | analysis report, or `path` |
| `scale <dir> [--page] [--ratio N [--source declared\|manual] \| --calibrate X0,Y0,X1,Y1 --length-m L]` | with a setter | `scale` (or the set scale: `op`, `source`, `denominator`, `meters_per_point`) |
| `material <dir> [--id --texture --tile-m W,H [--category] [--license]]` | with `--id` | `materials[]`, or the defined material (`op`, `id`, `texture_sha256`, `texture_px`, `tile_size_m`, `source`, `license`, `defaults`) |
| `paint <dir> --region IDS (--color \| --material) [...] [--tone #RRGGBB] [--grain] [--offset DX,DY]` | history | `op`, `project_revision`, `analysis_revision`, `pixels`, `area_pt2` |
| `styles` | — | `profiles[]` (surfaces with texture, tone, tile, grain; kind mapping) |
| `style <dir> [--profile] [--kind KIND=SURFACE\|none]... [--region ID=SURFACE\|none]... [--material ASSET=ID]... [--analysis] [--dry-run]` | history (one write) | as `apply_style` in MCP.md: `paints[]`, `missing[]`, `unassigned` |
| `check <dir> [--page]` | — | as `check_delivery` in MCP.md |
| `protect` / `unprotect <dir> --region IDS [--children] [--analysis]` | history | as `paint` |
| `undo` / `redo <dir>` | history head | `head`, `revision` |
| `history <dir>` | — | `revision`, `head`, `can_undo`, `redo`, `operations[]` (`op`, `parent`, `actor`, `type`, `time_unix_ms`, `active`, `analysis_revision`, `regions`, `summary`) |
| `export <dir> [--format png\|tiff\|pdf] [--page] [--dpi] [--layers] [--out]` (default dpi: 300, lowered to fit the memory budget, about 260 for A1, and for pdf lowered further in steps of 15 % while the texture images do not fit beside it; never below the analysis resolution) | `exports/` | png/tiff: `path`, `page`, `dpi`, `revision`, `layers`, `legend[]`, `quality`; pdf: `path`, `revision`, `pages[]` (per-class check), `aligned`, `signed_source`, `rasterized_textures` |

`--children` is `include` (default: enclosed regions such as furniture are painted too), `exclude`, or a comma list of enclosed region ids to include.

### Quality report (`export` png/tiff, `planpaint/quality/2`)

`safe` is true when no pixel outside the paint areas changed (`changed_outside_paint`), no dark pixel got lighter (`dark_lightened`) and no paint keeps less than 20 % of its line contrast. Per paint, `line_contrast` is the share of floor-to-line contrast kept; below 0.35 a warning suggests a lighter colour or lower opacity. Warnings also name dark pixels inside a paint (lines the analysis took for floor) and paints that show nowhere (covered or protected).

### PDF export

The original PDF bytes are kept as a prefix (incremental update); solids are vector fills with Multiply, textures clipped images. The written file is reopened and compared with the reference composition; `aligned` is false (and reported, not refused) when the per-class check fails. `--page` and `--layers` do not apply: every painted page is exported with its drawing.

## Policies

- Paints by the CLI are recorded as the user. Agents (MCP) may paint only candidate or user-approved regions (D-024); a user paint approves its regions for agents.
- Protected regions are never painted, by earlier or later paints, until `unprotect`.
- Undo and redo move the head; nothing is deleted. Editing after an undo starts a branch.
