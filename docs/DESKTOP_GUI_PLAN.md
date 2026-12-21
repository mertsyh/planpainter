# Desktop GUI plan (Roadmap Phase 6)

- **Status:** PROPOSED. Not started. Written by Antigravity on 2026-12-21; rewritten by Claude on the same day after a review against the code, `DECISIONS.md` and `TASKS.md`.
- **Starts when:** the maintainer schedules it. Painting quality (Q1–Q5) came first and is done; Phase 5 (beta packaging) is on hold. Starting the GUI before Phase 5 reorders the roadmap. That is a maintainer decision, recorded as a D-025-style amendment before G0 begins.
- **Decisions it depends on:**
  - D-004: headless first; a GUI reuses the same use cases and has no painting code of its own.
  - D-008 and ADR 0005: ports and adapters; apps depend on the `planpaint` facade only.
  - D-009: GUI framework, **OPEN**. This plan recommends a candidate; G1 decides.
  - D-012: Windows x64 first.
  - D-015: GUI-ready architecture.
  - D-016: no copyleft dependencies.
  - D-024 with the 2026-12-18 amendment: the agent decides; protection is the user's.
  - D-027 and ADR 0006: MCP over stdio, scoped to `--root`.
  - ADR 0001: page points.
  - ADR 0003: operation log.
  - ADR 0004: job runner, cancellation, events.
- **Rule for every phase:** the GUI is a client of the engine.
  - Every change is an engine operation in `history.jsonl`, so undo, redo, the CLI and MCP see the same project.
  - Exports never carry text or labels. Region numbers may be shown on screen only.

## 1. Goals and non-goals

**Goals**

1. Review and correct what the segmenter and agents produce: see every region, select it, repaint it, protect it, close a doorway, undo.
2. Paint a plan end to end without the CLI: analyze, scale, style, materials, delivery check, export.
3. Work alongside an agent on the same project: the agent paints through MCP, and the GUI shows each new revision within a second.
4. Run on ordinary Windows 10/11 PCs: integrated GPUs, 8 GB RAM, Remote Desktop sessions.

**Non-goals (this plan)**

- A drawing editor: the PDF is never changed, and no text, dimensions or legends are added (D-024 amendment).
- A second painting or composition engine inside the GUI.
- Network collaboration, accounts or cloud storage (D-002 local-first; ADR 0006: stdio only).
- macOS and Linux builds (D-012), although nothing Windows-only goes outside adapters.

## 2. Current engine facts the plan relies on

Checked against the code on 2026-12-21:

| Fact | Where |
|---|---|
| Facade `Engine` with analyze, regions, paint (solid, material, batch), `apply_style`, protect, undo and redo, scale, materials, `delivery_check`, quality, `compose_layers`, `painted`, export PNG/TIFF/PDF | `crates/planpaint/src/{lib,paint,style,delivery,pdf}.rs` |
| Analyses store a label map at the analysis dpi (default 150) and region records with parent, kind and state | `planpaint-store-fs`, `planpaint-vision` |
| Drawn door swings close their doorways (`segment/5`, Q5.2); manual barriers are `[x0, y0, x1, y1]` in page points | `planpaint-vision/src/doors.rs`, `analyze_with` |
| Region outlines can be traced from a mask | `planpaint_raster::trace::outline` |
| Pattern offset exists in the domain (`PatternSettings.offset_m`) but no CLI/MCP parameter sets it | `planpaint-domain/src/material.rs` |
| Single-writer `project.lock` held only during a write; a lock left by a crashed process holds `pid N` and must be removed by hand | `planpaint-store-fs/src/history.rs` |
| Agents cannot lift protection or undo user operations | `planpaint/src/paint.rs` (`undo_as`, `redo_as`) |
| Batch limits: `paint_batch` 100, `apply_style` 500 paints | `MAX_BATCH`, `MAX_STYLE_PAINTS` |
| PDF export without dpi: 300 dpi lowered to the budget (about 260 on A1), then in 15 % steps while textures do not fit (Q5.4) | `paint::export_dpi`, `pdf.rs` |
| Long operations take a `|| false` cancellation closure today; no `CancellationToken` or `EventSink` yet | `render_page(..., \|\| false)` |
| MCP server: 24 tools, stdio JSON-RPC, protocol `2025-06-18` / `2024-11-05` | `apps/planpaint-mcp` |
| Release binaries today: `pdfium.dll` 7.8 MB, `planpaint-mcp.exe` 5.3 MB, `planpaint.exe` 4.9 MB | `target/release` |

## 3. Stack recommendation (input to D-009)

**Recommended candidate:** `eframe`/`egui` on `wgpu`. G1 confirms or rejects it with measurements, against the other D-009 candidate, Tauri + React.

| Layer | Candidate | Why | Risk to measure in G1 |
|---|---|---|---|
| UI | `egui` (immediate mode) via `eframe` | One language and one build; a canvas with hover, selection and handles is natural; no WebView runtime. | Text quality and Turkish IME; accessibility is weaker than native or web UIs. |
| GPU | `wgpu`: DX12, then DX11 through the fallback adapter, then WARP | Works where OpenGL drivers are poor (old Intel, RDP). | Binary size, startup time under WARP. |
| Engine | `planpaint` facade, in process | No IPC; buffers go straight to textures. | A PDFium crash takes the GUI down. ADR 0004 already lists subprocess isolation before public beta. |
| Files | `rfd` (native dialogs), `notify` (watch the project) | Small and permissive. | Check licences with `cargo deny` (D-016). |
| Fonts | Embedded Noto Sans (OFL) or Inter (OFL) for Turkish glyphs | egui's default font lacks some Turkish glyphs. | Add the licence to third-party notices (D-010). |

**Tauri + React** stays the alternative. It needs WebView2, a JS toolchain and IPC for every pixel buffer. Choose it only if egui fails the G1 criteria for text, IME or accessibility.

**Targets, to be measured in G1, not promised:**

- cold start under 1 s;
- idle UI memory under 150 MB (the engine's budget is separate);
- smooth pan and zoom (at least 50 fps on an integrated GPU) on an A1 plan;
- `planpaint-desktop.exe` under 20 MB.

The whole package (desktop, MCP server, CLI, `pdfium.dll`) is then about 35–40 MB, or 15–20 MB zipped. The earlier "≤ 20 MB package" target does not hold: the three existing files alone are 18 MB.

## 4. User interface

The plan takes most of the window; panels collapse.

```text
+--------------------------------------------------------------------------------+
| Project ▾  Page 1/3 ▾ | V Select  M Box  B Barrier  R Rect  L Polygon | ↶ ↷ | Export |
+-------------+------------------------------------------------+-----------------+
| Projects    |                                                | Inspector       |
| Layers      |              plan canvas (tiles)               | (selection)     |
|  drawing    |   wheel: zoom at cursor; space/middle: pan     |  none: style,   |
|  paint      |   hover: region outline + kind, id, area       |   scale, check  |
|  regions    |   click / shift / box: select                  |  region(s):     |
|  barriers   |                                                |   paint, opacity|
| Regions     |                                                |   material,     |
|  filter by  |                                                |   tone, grain,  |
|  kind/state |                                                |   offset,       |
|  search     |                                                |   children,     |
|  words      |                                                |   protect       |
+-------------+------------------------------------------------+-----------------+
| x 412.5 pt  y 188.0 pt  (1:50 → 7.28 m) | tool hint | job: export 65 % [Cancel] | agent ● rev 18 |
+--------------------------------------------------------------------------------+
```

**Interface rules**

- The inspector shows only what applies to the current selection.
- **Shortcuts:**

  | Key | Action |
  |---|---|
  | V | select |
  | M | box select |
  | B | barrier |
  | R | rectangle shape |
  | L | polygon shape |
  | G | move |
  | H or Space | pan |
  | Ctrl+Z / Ctrl+Y | undo / redo |
  | Del | delete shape |
  | Esc | cancel |

- **Drag and drop:**
  - a `.pdf` file opens the "new project" dialog;
  - a `.png` or `.jpg` opens "define material" with that texture.
- **UI language:** Turkish and English from string tables. Code, logs and docs stay in English.

## 5. Engine work the GUI needs

New facade functions; all are framework-free and also useful to the CLI and MCP:

| API | Purpose | Notes |
|---|---|---|
| `hit_test(dir, rev, point_pt) -> Option<u32>` | region under the cursor | label map lookup; returns the deepest region; repeated clicks walk up to parents |
| `hit_test_rect(dir, rev, bbox_pt, kinds) -> Vec<u32>` | box selection | regions whose pixels lie inside the box (option: touching) |
| `region_outline(dir, rev, id) -> Vec<Vec<[f64; 2]>>` | hover and selection outline, convert to shape | `trace::outline` in page points, simplified |
| `compose_tile(dir, page, dpi, window, layers)` | viewport tiles | same composition as `compose_layers`, cropped; deterministic per tile |
| `CancellationToken` and `EventSink` through analyze, compose and export | ADR 0004 | replaces the `\|\| false` closures; stages: rendering, segmenting, assessing, composing, exporting, checking |
| Label map decode counted in the memory budget | CODEX_4A_REVIEW #7 | needed before many analyses are open |
| `pattern offset` on material paints in CLI/MCP | texture dragging | `PatternSettings.offset_m` exists already |

## 6. Manual shapes (ADR 0008, written in G4)

The segmenter cannot find everything: open passages, rooms drawn without closed lines, areas the user wants painted differently. Manual shapes cover that.

- **Domain:** `ManualShape { id, name, kind, z_order, geometry: Rect { x0, y0, x1, y1 } | Polygon { points } }` in page points.
- **Operations:** new additive kinds `create_shape`, `transform_shape`, `delete_shape`. Paint operations may target `shape:<id>` beside region ids. Old projects and old `history.jsonl` load unchanged (ADR 0003).
- **Rasterisation:**
  - A shape is rasterised to a mask on the analysis grid for the delivery check and previews.
  - At export it is rasterised on the export grid, or written as a vector clip.
  - The same Multiply and ink rules apply as for regions.
- **Order:** shapes paint above region paints, by `z_order`. Protection applies to shapes as well.
- **Agents:** `list_regions` gains a `shapes` list, so an agent can paint what the user drew. Agents may not delete or move user shapes, the same rule as for undo (D-024 amendment).
- **Convert a region to a shape:** the region's outline becomes a polygon shape. The user can then edit it, for example to split an open plan by hand.

ADR numbering: **ADR 0007** is the GUI stack (D-009, written at the end of G1). **ADR 0008** is manual shapes (written at the start of G4).

## 7. Agent connection (MCP)

**In-app "Connect an agent" dialog (G6)**

1. Finds `planpaint-mcp.exe` and `pdfium.dll` next to the app, and the projects folder (`--root`).
2. Shows a ready command or JSON block per client:
   - Claude Code: `claude mcp add planpaint -- "<dir>\planpaint-mcp.exe" --root "<projects>" --pdfium "<dir>\pdfium.dll"`;
   - Claude Desktop (`%APPDATA%\Claude\claude_desktop_config.json`);
   - Cursor (`.cursor/mcp.json`);
   - Codex and other stdio clients.
3. Writing a client's config file is optional. The app shows a preview, writes a `.bak` copy first, and never overwrites without confirmation.
4. **Test connection** starts the server, sends `initialize` and `tools/list`, and expects 24 tools.

**Live collaboration**

- The app watches the open project (`project.json` and `history.jsonl`; the manifest is replaced atomically). On a new revision it reloads the history and recomposes only the tiles whose paints changed.
- The status bar shows "agent painted 14 regions (revision 18)" with links to view the operations or undo them. The user can undo agent operations; the agent cannot undo the user's.
- **Writes and the lock:** every GUI write goes through the engine with `expected_revision`.
  - On a conflict the GUI reloads and asks before reapplying.
  - The lock is held only during a write, so waiting is short.
  - If the lock's `pid` is no longer running, the GUI offers to remove the stale lock. Today that is done by hand.

**What agents can and cannot do** (shown in the dialog)

- They see only projects under `--root`.
- They cannot paint protected regions or lift protection.
- They cannot undo the user's operations.
- They never add text or labels; exports carry none.

## 8. Phases

Each phase ends with tests green (`fmt`, `clippy -D warnings`, `check-deps`, `cargo deny`, the workspace tests). A short Codex review is run for G0, G4 and G6, as for other risky tasks. Days are estimates for one developer with an agent.

### G0. Engine readiness (2–3 days)

- **Already done (2026-12-21):**
  - MCP `export` accepts `ink`;
  - the duplicate workspace member is removed;
  - the NUL byte in `TASKS.md` is removed;
  - CLI `analyze` counts ink regions;
  - Q5.1 unit tests;
  - PDF export steps down when textures do not fit (Q5.4).
- **Work:**
  - The facade APIs of §5: hit tests, outline, tile composition.
  - `CancellationToken` and `EventSink` through analyze, compose and export.
  - Label map decode in the budget.
  - `offset` on material paints in CLI and MCP.
  - CLI usage errors before the engine starts: today `paint` and `export` call `engine()` after parsing. Make sure every usage test passes without `PLANPAINT_PDFIUM_DLL`.
  - `xtask`: allow `planpaint-desktop → planpaint` only.
- **Done when:**
  - hit test and outline are tested on the fixtures, including nested regions and ink;
  - a cancelled analyze or export leaves the project head unchanged (ADR 0004);
  - tiles composed separately equal the whole composition.

### G1. Viewport prototype and the D-009 decision (3–4 days)

- **Work:**
  - `apps/planpaint-desktop` with `eframe` and `wgpu` (DX12, DX11, WARP fallback); embedded Noto Sans or Inter; HiDPI.
  - **Tiled viewport:**
    - 512 or 1024 px tiles from `compose_tile` on a background thread;
    - LRU cache with a GPU memory cap (for example 64 tiles, 32 on low-memory machines);
    - dpi levels by zoom (72, 150, 300).
  - Zoom at the cursor, pan, hover outline via `hit_test` and `region_outline`.
- **Measure on Frej plan 09 (A1) and `ezgi-cati`:**
  - cold start;
  - idle and peak memory;
  - pan and zoom frame times on an integrated GPU and under WARP (RDP);
  - binary size;
  - Turkish text input.
- **Done when:** ADR 0007 records the measurements and the choice, and D-009 is ACCEPTED. If egui fails, the same prototype is built in Tauri before deciding.

### G2. Shell, projects, analysis, selection (4 days)

- **Work:**
  - Start screen: recent projects, choose the projects folder, new project from a PDF (button or drop). Page switcher; errors for bad pages.
  - **Analyze panel:**
    - dpi and `min_area_pt2` (default 20);
    - barriers drawn on the canvas;
    - progress and cancel;
    - switching between analysis revisions.
  - **Selection:**
    - click, Shift-click, box select (add or remove);
    - select by kind or state;
    - the region list with filters and word search; click to zoom to a region;
    - repeated clicks walk from child to parent.
  - Layers: drawing, paint, region outlines and ids (screen only), barriers, proposals.
- **Done when:** a user opens a PDF, analyses it, and selects and inspects any region by click, box or list on both test plans.

### G3. Painting, styles, scale, checks, export (5–6 days)

- **Work:**
  - **Inspector:**
    - colour (hex, palette, opacity), child policy;
    - material (define from a dropped texture with tile size, category, licence and origin);
    - pattern: rotation, scale, tone, grain, blend, offset (drag on the canvas).
  - **Styles:**
    - `apply_style` with a dry run listing what each kind gets, the missing textures (one-click define) and the unassigned regions;
    - per-region surface assignment for furniture and strips.
  - **Scale:** presets (1:20, 1:50, 1:100, 1:200) or two clicks plus a real length.
  - **Protection:** protect and unprotect, with a light hatch on the canvas for protected regions.
  - **History:** history list marking user and agent operations; undo and redo, also by count.
  - **Delivery check:** the list of unpainted regions, white islands and multi-fill stairs; click zooms to the problem and outlines it.
  - **Export:**
    - PNG or TIFF (dpi, layers, quality report);
    - PDF (ink neutral or original), showing the chosen dpi, alignment summary and "show in folder".
- **Done when:** Frej plan 09 is painted to the bohem result of 2026-12-21 and exported without any CLI command, and the delivery check is ok.

### G4. Barriers and manual shapes (5–7 days)

- **Work:**
  - ADR 0008 and the domain types and operations of §6.
  - **Barrier tool:** draw with an axis lock; show gap proposals as dashed lines and accept one with a click; reanalyse with progress.
  - **Rectangle tool:** exact x, y, width and height in the inspector (pt, or m when scaled).
  - **Polygon tool:**
    - click points; close on the first point, Enter or double click;
    - Backspace removes the last point; Shift locks to 0°, 45° or 90°;
    - snap to shape corners and to ink edges near the cursor;
    - self-intersection is refused.
- **Done when:** shapes and barriers are in `history.jsonl`, undo and redo work, and PNG, TIFF and PDF exports match the screen. The PDF alignment check covers shape paints.

### G5. Editing shapes (4–5 days)

- **Work:**
  - Move: drag; Shift locks an axis; arrow keys move 1 pt (Shift: 10 pt, Ctrl: 0.25 pt). One `transform_shape` per drag, so one undo step.
  - Resize rectangles with 8 handles; rotate.
  - Edit polygon vertices: drag a vertex, double-click an edge to add one, Del to remove one.
  - Convert a region to a shape; duplicate (Ctrl+D) and copy/paste.
  - Z-order (bring forward, send backward).
  - Edit barrier endpoints, then reanalyse.
- **Done when:** every edit is one undoable operation and exports match the screen.

### G6. Agent connection and live sync (3–4 days)

- **Work:** the dialog and live collaboration of §7; stale-lock recovery; shapes in MCP (`list_regions` → `shapes`, paint targets `shape:<id>`).
- **Done when:**
  - a client is connected without editing JSON by hand;
  - a paint made through MCP shows in the open app within 1 s;
  - a conflicting GUI write is detected and handled without loss.

### G7. Hardening and packaging (Phase 5 items, 4–6 days)

- **Robustness:**
  - low-memory runs (8 GB, A0 at 300 dpi): no crash, a clear message, a suggested dpi;
  - malformed PDFs: decide on subprocess isolation for PDFium (ADR 0004 open question);
  - single instance per project; clean shutdown of the PDFium worker.
- **Test matrix:**
  - Windows 10 and 11;
  - scaling at 100, 125, 150 and 200 %;
  - Intel integrated, NVIDIA and AMD GPUs, WARP over RDP;
  - Turkish paths and file names (`C:\Kullanıcılar\Ömer\Çatı Planı.pdf`).
- **Release:**
  - release profile (`lto = "thin"`, `strip = true`), icon and version resource;
  - installer (MSI with WiX, or Inno Setup) and a portable zip, both with `planpaint-desktop.exe`, `planpaint-mcp.exe`, `planpaint.exe`, `pdfium.dll` and `THIRD_PARTY_NOTICES.txt` (D-010).
- **CI:** build, clippy, `cargo deny` and the package for the desktop app.
- **Done when:** a clean Windows 10/11 machine installs and runs it with no other runtime, and the matrix is green.

## 9. Summary

| Phase | Focus | Days |
|---|---|---|
| G0 | Engine APIs, cancellation, small fixes | 2–3 |
| G1 | Viewport prototype, ADR 0007, D-009 | 3–4 |
| G2 | Shell, projects, analysis, selection | 4 |
| G3 | Painting, styles, scale, checks, export | 5–6 |
| G4 | Barriers, rectangle and polygon shapes (ADR 0008) | 5–7 |
| G5 | Moving and editing shapes | 4–5 |
| G6 | Agent connection, live sync | 3–4 |
| G7 | Hardening, test matrix, installer | 4–6 |
| **Total** | | **30–39 working days (6–8 weeks)** |

A usable first version (G0–G3, about 3 weeks) opens, analyses, selects, paints, checks and exports. G4–G6 add drawing, editing and live agent work on top.

## 10. Risks

| Risk | Mitigation |
|---|---|
| egui text, IME or accessibility not good enough | G1 measures it; Tauri is the fallback. |
| PDFium crash on a bad PDF kills the GUI | Subprocess isolation (G7, ADR 0004). |
| Tile composition differs from the whole page at seams | G0 test: tiles equal the whole composition. |
| Live reload during a long user edit | Edits are recorded at mouse-up; conflicts go through `expected_revision`. |
| Shapes break replay or older readers | Additive operation kinds; ADR 0008; old-project fixtures in tests. |
| Roadmap reorder (GUI before Phase 5) | Maintainer decision before G0. |
